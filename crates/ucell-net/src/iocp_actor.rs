//! Windows IOCP completion -> Actor mailbox bridge.
//!
//! Native CodeImage remains pinned across OS completion, conversion,
//! mailbox queuing, handler execution, and guest message destructor.
//! This intentionally does not run blocking GQCS on Actor scheduler threads.
#![cfg(windows)]
use ucell_io::windows_iocp::{IoDirection,IocpWriter};
use ucell_io::{Completion,OpError,OpToken};
use ucell_lifecycle::PinnedResource;
use ucell_runtime::{ActorRef,SendError};

/// On backpressure the original pinned mailbox message is RETURNED,
/// not dropped. The caller may retry asynchronously with the same
/// ActorRef or route it to a supervisor/dead-letter handler.
pub enum ForwardError<M>{
    CallbackPanicked,
    Admission(SendError<PinnedResource<M>>),
}
impl<M> std::fmt::Debug for ForwardError<M>{
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        match self{
            Self::CallbackPanicked=>f.write_str("CallbackPanicked"),
            Self::Admission(SendError::Full(_))=>f.write_str("MailboxFull"),
            Self::Admission(SendError::Closed(_))=>f.write_str("ActorClosed"),
            Self::Admission(SendError::RuntimeStopped(_))=>f.write_str("RuntimeStopped"),
        }
    }
}
/// Poll exactly one already-acknowledged IOCP completion. A dedicated
/// Host completion worker must call IocpWriter::poll_kernel() first.
///
/// The Guest mapping callback and its unwind payload are executed while
/// ConfirmedCompletion retains the precise original CodeImage. The
/// resulting PinnedResource<M> moves intact into the Actor's mailbox.
///
/// Returns Ok(false) when no completion is ready, Ok(true) when one
/// completion was accepted by the destination Actor mailbox.
pub fn try_forward_one<M,F>(
    writer:&IocpWriter,
    target:&ActorRef<PinnedResource<M>>,
    mapper:F,
)->Result<bool,ForwardError<M>>
where M:Send+'static,
      F:FnOnce(OpToken,IoDirection,Completion,Option<Vec<u8>>)->M,
{
    let Some(event)=writer.try_take_ready() else{
        return Ok(false);
    };
    let message=event.dispatch(mapper)
        .map_err(|error|match error{
            OpError::CallbackPanicked=>ForwardError::CallbackPanicked,
            _=>ForwardError::CallbackPanicked,
        })?;
    target.try_send(message).map_err(ForwardError::Admission)?;
    Ok(true)
}

/// Retry an already-converted pinned native completion without rerunning
/// a potentially side-effecting Guest callback. This is suitable after
/// ForwardError::Admission(SendError::Full(original_message)).
pub fn retry_pinned<M:Send+'static>(
    target:&ActorRef<PinnedResource<M>>,
    message:PinnedResource<M>,
)->Result<(),SendError<PinnedResource<M>>>{
    target.try_send(message)
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::net::{TcpListener,TcpStream};
    use std::sync::{Arc,mpsc};
    use std::time::Duration;
    use ucell_code_lifetime::CodeImage;
    use ucell_lifecycle::{ResidencyRegistry,RetainReason};
    use ucell_runtime::{ActorDecision,Runtime};

    #[test]
    fn iocp_actor_delivery_owns_exact_native_image_through_handler(){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let client=TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (_server,_)=listener.accept().unwrap();
        let registry=Arc::new(ResidencyRegistry::new());
        let id=[180u8;32];
        registry.register(Arc::new(CodeImage::new(180,id,1,()))).unwrap();
        let runtime=Runtime::new(1,2).unwrap();
        let (tx,rx)=mpsc::sync_channel(1);
        let owner=Arc::clone(&registry);
        let actor=runtime.spawn(4,move|msg:PinnedResource<usize>,_|{
            assert_eq!(*msg.get(),180);
            assert!(owner.pins(id).unwrap()>0);
            tx.send(*msg.get()).unwrap();
            ActorDecision::Stop
        }).unwrap();
        let writer=IocpWriter::new(2).unwrap();
        let socket=writer.register(client).unwrap();
        let token=writer.send(socket,vec![1],
            registry.pin(id,RetainReason::NativeIo).unwrap()).unwrap();
        let mut accepted=false;
        for _ in 0..30{
            writer.poll_kernel(Duration::from_millis(100)).unwrap();
            if try_forward_one(&writer,&actor,|completed,direction,result,data|{
                assert_eq!(completed,token);
                assert_eq!(direction,IoDirection::Send);
                assert!(data.is_none());
                assert_eq!(result.result,ucell_io::IoResult::Bytes(1));
                180usize
            }).unwrap(){
                accepted=true;break;
            }
        }
        assert!(accepted);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(),180);
        // Actor handler may finish before the message destructor completes.
        // Its exact residency pin is released after that destructor.
        let until=std::time::Instant::now()+Duration::from_secs(2);
        while registry.pins(id).unwrap()!=0{
            assert!(std::time::Instant::now()<until);
            std::thread::yield_now();
        }
        assert!(registry.reclaim(id));
    }

    #[test]
    fn mailbox_overflow_returns_the_same_pinned_guest_message_for_retry(){
        use std::sync::mpsc;
        use std::time::{Duration,Instant};
        let registry=Arc::new(ResidencyRegistry::new());
        let release=[181u8;32];
        registry.register(Arc::new(CodeImage::new(181,release,1,()))).unwrap();
        let runtime=Runtime::new(1,4).unwrap();
        let (entered_tx,entered_rx)=mpsc::sync_channel(1);
        let (unblock_tx,unblock_rx)=mpsc::sync_channel(1);
        let (handled_tx,handled_rx)=mpsc::sync_channel(3);
        let actor=runtime.spawn(1,move |value:PinnedResource<usize>,_|{
            let ordinal=*value.get();
            if ordinal==1{
                entered_tx.send(()).unwrap();
                unblock_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            }
            handled_tx.send(ordinal).unwrap();
            ActorDecision::Continue
        }).unwrap();
        let protect=|ordinal|{
            PinnedResource::new(ordinal,
                registry.pin(release,RetainReason::Callback).unwrap())
        };
        assert!(actor.try_send(protect(1)).is_ok());
        entered_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(actor.try_send(protect(2)).is_ok()); // queued
        let pending=retry_pinned(&actor,protect(3));
        let original=match pending{
            Err(SendError::Full(message))=>message,
            _=>panic!("mailbox did not preserve the rejected pinned value")
        };
        assert_eq!(*original.get(),3);
        assert_eq!(registry.pins(release),Ok(3));
        unblock_tx.send(()).unwrap();
        assert_eq!(handled_rx.recv_timeout(Duration::from_secs(2)).unwrap(),1);
        assert_eq!(handled_rx.recv_timeout(Duration::from_secs(2)).unwrap(),2);
        assert!(retry_pinned(&actor,original).is_ok());
        assert_eq!(handled_rx.recv_timeout(Duration::from_secs(2)).unwrap(),3);
        actor.close();
        let deadline=Instant::now()+Duration::from_secs(2);
        while registry.pins(release).unwrap()!=0{
            assert!(Instant::now()<deadline);
            std::thread::yield_now();
        }
        assert!(registry.reclaim(release));
    }

    #[test]
    fn received_iocp_bytes_remain_pinned_through_actor_mailbox(){
        use std::io::Write;
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let client=TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut server,_)=listener.accept().unwrap();
        let residency=Arc::new(ResidencyRegistry::new());
        let image=[182u8;32];
        residency.register(Arc::new(CodeImage::new(182,image,1,()))).unwrap();
        let runtime=Runtime::new(1,4).unwrap();
        let (tx,rx)=mpsc::sync_channel(1);
        let registry=Arc::clone(&residency);
        let actor=runtime.spawn(4,move|msg:PinnedResource<Vec<u8>>,_|{
            assert!(registry.pins(image).unwrap()>0);
            tx.send(msg.get().clone()).unwrap();
            ActorDecision::Stop
        }).unwrap();
        let writer=IocpWriter::new_with_io_limits(2,1,64,64).unwrap();
        let socket=writer.register(client).unwrap();
        let token=writer.recv(socket,64,
            residency.pin(image,RetainReason::NativeIo).unwrap()).unwrap();
        server.write_all(b"hello").unwrap();
        let mut forwarded=false;
        for _ in 0..30{
            writer.poll_kernel(Duration::from_millis(100)).unwrap();
            if try_forward_one(&writer,&actor,|current,direction,completion,received|{
                assert_eq!(current,token);
                assert_eq!(direction,IoDirection::Receive);
                let n=match completion.result{
                    ucell_io::IoResult::Bytes(n)=>n,
                    _=>panic!("receive failed")
                };
                let bytes=received.expect("recv data missing");
                assert_eq!(bytes.len(),n);
                assert_eq!(bytes.as_slice(),&b"hello"[..n]);
                bytes
            }).unwrap(){
                forwarded=true;break;
            }
        }
        assert!(forwarded);
        let result=rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(!result.is_empty());
        assert_eq!(result.as_slice(),&b"hello"[..result.len()]);
        let end=std::time::Instant::now()+Duration::from_secs(2);
        while residency.pins(image).unwrap()!=0{
            assert!(std::time::Instant::now()<end);
            std::thread::yield_now();
        }
        assert!(residency.reclaim(image));
    }
}
