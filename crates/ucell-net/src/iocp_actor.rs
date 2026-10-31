//! Windows IOCP completion -> Actor mailbox bridge.
//!
//! Native CodeImage remains pinned across OS completion, conversion,
//! mailbox queuing, handler execution, and guest message destructor.
//! This intentionally does not run blocking GQCS on Actor scheduler threads.
#![cfg(windows)]
use ucell_io::windows_iocp::IocpWriter;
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
      F:FnOnce(OpToken,Completion)->M,
{
    let Some((token,completion))=writer.try_take_ready() else{
        return Ok(false);
    };
    let message=completion.dispatch(|outcome|mapper(token,outcome))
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
            if try_forward_one(&writer,&actor,|completed,result|{
                assert_eq!(completed,token);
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
}
