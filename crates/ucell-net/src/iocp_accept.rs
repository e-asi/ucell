//! Windows AcceptEx -> attached IOCP socket -> pinned Actor delivery.
//! Never invoke Guest code or block in GQCS while holding an Actor
//! mailbox or an IOCP driver mutex.
#![cfg(windows)]

use std::io;
use std::panic::{catch_unwind,AssertUnwindSafe};
use ucell_io::windows_acceptex::{
    AcceptedConnection,AcceptOutcome,AcceptToken,IocpAcceptor,
};
use ucell_io::windows_iocp::{IocpWriter,SocketId};
use ucell_lifecycle::{ImagePin,PinnedResource,RetainReason};
use ucell_runtime::{ActorRef,SendError};

/// The Host can retry a failed attach WITHOUT discarding the accepted
/// socket. A mailbox backpressure error likewise owns the exact
/// already-mapped, version-pinned guest message.
pub enum AcceptForwardError<M>{
    InvalidPinReason,
    Accept(io::Error),
    Attach{error:io::Error,accepted:AcceptedConnection},
    MapperPanicked{socket:SocketId},
    Admission(SendError<PinnedResource<M>>),
}
impl<M> std::fmt::Debug for AcceptForwardError<M>{
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        match self{
            Self::InvalidPinReason=>f.write_str("InvalidPinReason"),
            Self::Accept(e)=>f.debug_tuple("Accept").field(e).finish(),
            Self::Attach{error,accepted}=>f.debug_struct("Attach")
                .field("error",error).field("accepted",accepted).finish(),
            Self::MapperPanicked{socket}=>f.debug_struct("MapperPanicked")
                .field("socket",socket).finish(),
            Self::Admission(SendError::Full(_))=>f.write_str("MailboxFull"),
            Self::Admission(SendError::Closed(_))=>f.write_str("ActorClosed"),
            Self::Admission(SendError::RuntimeStopped(_))=>
                f.write_str("RuntimeStopped"),
        }
    }
}

/// Consume exactly one kernel-accepted connection if ready. The accepted
/// socket is associated with the full-duplex transport's completion
/// port ONCE. Callback pin is held through mapper and mailbox message.
///
/// Ok(None): no result was ready. Ok(Some((accept_token,socket_id))):
/// successfully admitted a pinned Actor notification. On admission
/// failure, the original message (and its native CodeImage) is returned,
/// so the caller can use iocp_actor::retry_pinned without rerunning mapper.
pub fn try_forward_accepted<M,F>(
    acceptor:&IocpAcceptor,
    transport:&IocpWriter,
    actor:&ActorRef<PinnedResource<M>>,
    guard:ImagePin,
    mapper:F,
)->Result<Option<(AcceptToken,SocketId)>,AcceptForwardError<M>>
where M:Send+'static,
      F:FnOnce(AcceptToken,SocketId)->M,
{
    if guard.reason()!=RetainReason::Callback{
        return Err(AcceptForwardError::InvalidPinReason);
    }
    let Some(AcceptOutcome{token,result})=acceptor.try_take_ready() else{
        return Ok(None);
    };
    let accepted=result.map_err(AcceptForwardError::Accept)?;
    let socket=accepted.attach_to(transport).map_err(|(error,accepted)|
        AcceptForwardError::Attach{error,accepted}
    )?;
    let mapped=catch_unwind(AssertUnwindSafe(||mapper(token,socket)));
    let message=match mapped{
        Ok(message)=>PinnedResource::new(message,guard),
        Err(payload)=>{
            // The panic payload may execute old native guest Drop glue.
            // Hold guard until after it has been destroyed.
            drop(payload);
            // A mapper that failed must not strand an attached socket.
            transport.close_socket(socket);
            return Err(AcceptForwardError::MapperPanicked{socket});
        }
    };
    actor.try_send(message).map_err(AcceptForwardError::Admission)?;
    Ok(Some((token,socket)))
}

/// Retry a previously failed attachment with the SAME connected socket.
/// Never re-issue AcceptEx or double-create the connection.
pub fn retry_attach(
    accepted:AcceptedConnection,transport:&IocpWriter
)->Result<SocketId,(io::Error,AcceptedConnection)>{
    accepted.attach_to(transport)
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::net::{IpAddr,Ipv4Addr,SocketAddr,TcpStream};
    use std::sync::{Arc,mpsc};
    use std::time::Duration;
    use ucell_code_lifetime::CodeImage;
    use ucell_lifecycle::ResidencyRegistry;
    use ucell_runtime::{Runtime,ActorDecision};

    #[test]
    fn accepted_socket_is_attached_and_delivered_with_guest_pin(){
        let address=SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST),0);
        let acceptor=IocpAcceptor::bind(address,2).unwrap();
        let pending=acceptor.post().unwrap();
        let _peer=TcpStream::connect(acceptor.local_addr().unwrap()).unwrap();
        let registry=Arc::new(ResidencyRegistry::new());
        let image=[192u8;32];
        registry.register(Arc::new(CodeImage::new(192,image,1,()))).unwrap();
        let transport=IocpWriter::new_with_io_limits(4,2,1024,1024).unwrap();
        let runtime=Runtime::new(1,2).unwrap();
        let (tx,rx)=mpsc::sync_channel(1);
        let owner=Arc::clone(&registry);
        let actor=runtime.spawn(4,move|msg:PinnedResource<(AcceptToken,SocketId)>,_|{
            assert_eq!(msg.version(),192);
            assert!(owner.pins(image).unwrap()>0);
            tx.send(*msg.get()).unwrap();
            ActorDecision::Stop
        }).unwrap();
        let mut forwarded=false;
        for _ in 0..30{
            acceptor.poll_kernel(Duration::from_millis(100)).unwrap();
            if try_forward_accepted(
                &acceptor,&transport,&actor,
                registry.pin(image,RetainReason::Callback).unwrap(),
                |token,socket|(token,socket)
            ).unwrap().is_some(){
                forwarded=true;break;
            }
        }
        assert!(forwarded);
        let (received,connection)=rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(received,pending);
        assert!(transport.unregister(connection));
        let deadline=std::time::Instant::now()+Duration::from_secs(2);
        while registry.pins(image).unwrap()>0{
            assert!(std::time::Instant::now()<deadline);
            std::thread::yield_now();
        }
        assert!(registry.reclaim(image));
    }

    #[test]
    fn acceptance_failure_returns_connected_socket_for_later_handoff(){
        let address=SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST),0);
        let acceptor=IocpAcceptor::bind(address,2).unwrap();
        acceptor.post().unwrap();
        let _peer=TcpStream::connect(acceptor.local_addr().unwrap()).unwrap();
        let transport=IocpWriter::new_with_io_limits(1,1,64,64).unwrap();
        transport.stop(); // deliberately reject newly accepted sockets
        let mut saved=None;
        for _ in 0..30{
            acceptor.poll_kernel(Duration::from_millis(100)).unwrap();
            if let Some(outcome)=acceptor.try_take_ready(){
                let accepted=outcome.result.unwrap();
                let error=retry_attach(accepted,&transport).unwrap_err();
                assert_eq!(error.0.kind(),io::ErrorKind::Other);
                saved=Some(error.1);break;
            }
        }
        let accepted=saved.expect("lost accepted socket");
        assert!(accepted.peer_addr().is_ok());
        let replacement=IocpWriter::new_with_io_limits(1,1,64,64).unwrap();
        let socket=retry_attach(accepted,&replacement).unwrap();
        assert!(replacement.unregister(socket));
    }
}
