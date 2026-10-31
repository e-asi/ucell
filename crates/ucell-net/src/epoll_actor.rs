//! Linux epoll readiness -> generation-safe, version-pinned Actor events.
//!
//! The Host runs epoll_wait outside Actor scheduler workers. Readiness
//! does NOT itself complete any asynchronous kernel buffer: actual I/O
//! must use short nonblocking read/write syscalls, then rearm EPOLLONESHOT.
#![cfg(target_os="linux")]
use std::io;
use ucell_lifecycle::PinnedResource;
use ucell_runtime::{ActorRef,SendError};
use crate::linux_epoll::{EpollReady,EpollToken,EpollError,EpollReactor};
use crate::linux_stream::{EpollIoTurn,ReadTurn,FlushReport};

pub enum EpollForwardError<M>{
    NoNativePin,
    CallbackPanicked,
    Admission(SendError<PinnedResource<M>>),
}
impl<M> std::fmt::Debug for EpollForwardError<M>{
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        match self{
            Self::NoNativePin=>f.write_str("NoNativePin"),
            Self::CallbackPanicked=>f.write_str("CallbackPanicked"),
            Self::Admission(SendError::Full(_))=>f.write_str("MailboxFull"),
            Self::Admission(SendError::Closed(_))=>f.write_str("ActorClosed"),
            Self::Admission(SendError::RuntimeStopped(_))=>
                f.write_str("RuntimeStopped"),
        }
    }
}
/// Try to route ONE readiness event into a bounded Actor mailbox.
/// On backpressure the converted message and its exact old image pin
/// are returned as the error, not silently destroyed.
pub fn forward_ready<M,F>(
    event:EpollReady,
    actor:&ActorRef<PinnedResource<M>>,
    map:F,
)->Result<(),EpollForwardError<M>>
where M:Send+'static,
      F:FnOnce(EpollToken,bool,bool,bool,bool)->M,
{
    let message=event.dispatch(map).map_err(|reason|match reason{
        EpollError::NoNativePin=>EpollForwardError::NoNativePin,
        EpollError::CallbackPanicked=>EpollForwardError::CallbackPanicked,
    })?;
    actor.try_send(message).map_err(EpollForwardError::Admission)
}
/// Forward a completed bounded nonblocking TCP read/write turn as
/// ONE CodeImage-pinned Actor mailbox message. The received bytes and
/// partial-write status must not escape the pinned event unguarded.
pub fn forward_io_turn<M,F>(
    turn:EpollIoTurn,
    actor:&ActorRef<PinnedResource<M>>,
    map:F
)->Result<(),EpollForwardError<M>>
where M:Send+'static,
      F:FnOnce(
          EpollToken,bool,bool,bool,ReadTurn,
          Option<FlushReport>,Option<io::Error>
      )->M,
{
    let message=turn.dispatch(map).map_err(|reason|match reason{
        EpollError::NoNativePin=>EpollForwardError::NoNativePin,
        EpollError::CallbackPanicked=>EpollForwardError::CallbackPanicked,
    })?;
    actor.try_send(message).map_err(EpollForwardError::Admission)
}
/// Dedicated Host driver owns epoll_poll() and may send these pinned
/// messages to an Actor, never blocking its scheduler worker.
pub fn poll_ready(
    reactor:&EpollReactor,timeout:std::time::Duration
)->io::Result<Vec<EpollReady>>{
    reactor.poll(timeout)
}
#[cfg(test)]
mod tests{
    use super::*;
    use std::net::{TcpListener,TcpStream};
    use std::sync::{Arc,mpsc};
    use std::time::Duration;
    use std::time::Instant;
    use ucell_code_lifetime::CodeImage;
    use ucell_lifecycle::{ResidencyRegistry,RetainReason};
    use ucell_runtime::{ActorDecision,Runtime};
    use crate::linux_epoll::EpollInterest;

    #[test]
    fn epoll_writable_event_delivered_after_socket_unregister_with_old_pin(){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let client=TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (_peer,_)=listener.accept().unwrap();
        let registry=Arc::new(ResidencyRegistry::new());
        let image=[203u8;32];
        registry.register(Arc::new(CodeImage::new(203,image,1,()))).unwrap();
        let epoll=EpollReactor::new(1,8).unwrap();
        let token=epoll.register_pinned(
            client,EpollInterest::WRITE,
            registry.pin(image,RetainReason::NativeIo).unwrap()
        ).unwrap();
        let mut ready=poll_ready(&epoll,Duration::from_secs(2)).unwrap();
        assert_eq!(ready.len(),1);
        epoll.unregister(token).unwrap();
        assert!(!registry.reclaim(image));
        let runtime=Runtime::new(1,2).unwrap();
        let (tx,rx)=mpsc::sync_channel(1);
        let owner=Arc::clone(&registry);
        let actor=runtime.spawn(4,move|value:PinnedResource<EpollToken>,_|{
            assert_eq!(value.version(),203);
            assert!(owner.pins(image).unwrap()>0);
            tx.send(*value.get()).unwrap();
            ActorDecision::Stop
        }).unwrap();
        forward_ready(ready.remove(0),&actor,|id,_,writable,_,_|{
            assert!(writable);id
        }).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(),token);
        let deadline=Instant::now()+Duration::from_secs(2);
        while registry.pins(image).unwrap()!=0{
            assert!(Instant::now()<deadline);
            std::thread::yield_now();
        }
        assert!(registry.reclaim(image));
    }
}
