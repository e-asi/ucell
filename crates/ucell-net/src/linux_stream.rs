//! Bounded Linux native-epoll TCP write queue.
//!
//! epoll is readiness, not kernel-owned completion. The Host drains a
//! short nonblocking syscall budget and only then rearms EPOLLONESHOT.
//! Guest-native buffers are always paired with their original image pin.
#![cfg(target_os="linux")]

use std::collections::{HashMap,VecDeque};
use std::io;
use std::sync::{Mutex,MutexGuard};
use ucell_lifecycle::{ImagePin,RetainReason};
use crate::linux_epoll::{EpollInterest,EpollReactor,EpollSocketLease,EpollToken};

fn lock<T>(mutex:&Mutex<T>)->MutexGuard<'_,T>{
    mutex.lock().unwrap_or_else(|poison|poison.into_inner())
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum QueueReject{
    Closed,Empty,TooLarge,Full,ConnectionFull,InvalidNativePin,
}
/// Errors always return ownership of the original submission; never
/// run native Drop glue while the write-queue mutex is held.
pub struct RejectedWrite{
    pub reason:QueueReject,
    pub bytes:Vec<u8>,
    pub pin:Option<ImagePin>,
}
impl std::fmt::Debug for RejectedWrite{
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
        f.debug_struct("RejectedWrite")
            .field("reason",&self.reason)
            .field("bytes",&self.bytes.len())
            .field("native_pin",&self.pin.is_some())
            .finish()
    }
}
struct Pending{
    bytes:Vec<u8>,
    offset:usize,
    pin:Option<ImagePin>,
}
impl Pending{
    fn remaining(&self)->usize{self.bytes.len()-self.offset}
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct FlushReport{
    pub written:usize,
    pub completed:usize,
    pub blocked:bool,
    pub remaining:usize,
}
impl FlushReport{
    pub fn interest(&self)->EpollInterest{
        if self.remaining!=0{EpollInterest::READ_WRITE}
        else{EpollInterest::READ}
    }
}
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub struct QueueStats{
    pub connections:usize,
    pub pending_bytes:usize,
    pub pending_messages:usize,
    pub closed:bool,
}
struct QueueState{
    pending:HashMap<EpollToken,VecDeque<Pending>>,
    total:usize,
    messages:usize,
    closed:bool,
}
/// All accepted queue submissions are owned by this Host queue until
/// their short nonblocking write finishes or Host explicitly cancels.
pub struct EpollWriteQueue{
    state:Mutex<QueueState>,
    global_budget:usize,
    per_connection_budget:usize,
    max_message:usize,
    turn_budget:usize,
}
impl EpollWriteQueue{
    pub fn new(
        global_budget:usize,per_connection_budget:usize,
        max_message:usize,turn_budget:usize
    )->io::Result<Self>{
        if global_budget==0||per_connection_budget==0||
           max_message==0||turn_budget==0||
           max_message>per_connection_budget||
           per_connection_budget>global_budget{
            return Err(io::Error::new(io::ErrorKind::InvalidInput,
                                      "invalid native TCP queue limits"));
        }
        Ok(Self{
            state:Mutex::new(QueueState{
                pending:HashMap::new(),total:0,
                messages:0,closed:false,
            }),
            global_budget,per_connection_budget,max_message,turn_budget,
        })
    }
    pub fn enqueue(
        &self,token:EpollToken,bytes:Vec<u8>,pin:Option<ImagePin>
    )->Result<(),RejectedWrite>{
        let size=bytes.len();
        let reason=if pin.as_ref().is_some_and(|p|
            p.reason()!=RetainReason::NativeIo
        ){Some(QueueReject::InvalidNativePin)}
        else if size==0{Some(QueueReject::Empty)}
        else if size>self.max_message{Some(QueueReject::TooLarge)}
        else{None};
        if let Some(reason)=reason{
            return Err(RejectedWrite{reason,bytes,pin});
        }
        // Bytes and ImagePin remain owned outside the mutex on every
        // rejection path; accepted values move into the bounded queue.
        let mut entry=Some(Pending{bytes,offset:0,pin});
        let result={
            let mut state=lock(&self.state);
            if state.closed{Err(QueueReject::Closed)}
            else if state.total.checked_add(size)
                .filter(|n|*n<=self.global_budget).is_none(){
                Err(QueueReject::Full)
            }else{
                let connection_used=state.pending.get(&token)
                    .map(|items|items.iter().map(Pending::remaining).sum::<usize>())
                    .unwrap_or(0);
                if connection_used.checked_add(size)
                    .filter(|n|*n<=self.per_connection_budget).is_none(){
                    Err(QueueReject::ConnectionFull)
                }else{
                    state.pending.entry(token).or_default()
                        .push_back(entry.take().expect("admitted pending"));
                    state.total+=size;
                    state.messages+=1;
                    Ok(())
                }
            }
        };
        match result{
            Ok(())=>Ok(()),
            Err(reason)=>{
                let rejected=entry.take().expect("rejected pending");
                Err(RejectedWrite{reason,bytes:rejected.bytes,pin:rejected.pin})
            }
        }
    }
    /// Perform bounded, actual nonblocking write syscalls with the
    /// exact same registered socket lease. No Guest callback executes
    /// under the queue lock. Completed native pins are released AFTER
    /// releasing the queue lock.
    pub fn flush(
        &self,token:EpollToken,lease:&EpollSocketLease
    )->io::Result<FlushReport>{
        if lease.token()!=token{
            return Err(io::Error::new(io::ErrorKind::InvalidInput,
                                      "mismatched native socket lease"));
        }
        let mut completed=Vec::new();
        let mut written=0usize;
        let mut blocked=false;
        let mut failure=None;
        let remaining={
            let mut state=lock(&self.state);
            if state.closed{return Err(io::Error::other("write queue closed"));}
            let queue=state.pending.remove(&token).unwrap_or_default();
            // Ownership remains in this function while writing. The
            // queue state mutex prevents competing flushes/enqueues
            // from overtaking this token's earlier writes.
            let mut queue=queue;
            while written<self.turn_budget{
                let Some(front)=queue.front_mut() else{break;};
                let chunk=(self.turn_budget-written).min(front.remaining());
                match lease.write_nonblocking(
                    &front.bytes[front.offset..front.offset+chunk]
                ){
                    Ok(0)=>{
                        failure=Some(io::Error::new(
                            io::ErrorKind::WriteZero,"native epoll TCP write zero"
                        ));
                        break;
                    }
                    Ok(size)=>{
                        front.offset+=size;
                        written+=size;
                        state.total-=size;
                        if front.remaining()==0{
                            completed.push(queue.pop_front().expect("front"));
                            state.messages-=1;
                        }
                    }
                    Err(error) if error.kind()==io::ErrorKind::Interrupted=>continue,
                    Err(error) if error.kind()==io::ErrorKind::WouldBlock=>{
                        blocked=true;break;
                    }
                    Err(error)=>{
                        failure=Some(error);break;
                    }
                }
            }
            let left=queue.iter().map(Pending::remaining).sum::<usize>();
            if !queue.is_empty(){state.pending.insert(token,queue);}
            left
        };
        let count=completed.len();
        // Native callback/resource destructor work is ALWAYS outside
        // the lock, even when the syscall failed after a partial write.
        drop(completed);
        if let Some(error)=failure{return Err(error);}
        Ok(FlushReport{written,completed:count,blocked,remaining})
    }
    /// Called AFTER a Host has dispatched the readiness event. It
    /// chooses writable interest iff a bounded output queue exists.
    /// The Actor scheduler must never block on the poll thread.
    pub fn flush_and_rearm(
        &self,reactor:&EpollReactor,token:EpollToken
    )->io::Result<FlushReport>{
        let lease=reactor.socket(token)?;
        let result=self.flush(token,&lease)?;
        reactor.rearm(token,result.interest())?;
        Ok(result)
    }
    pub fn pending_bytes(&self,token:EpollToken)->usize{
        let state=lock(&self.state);
        state.pending.get(&token).map(|q|
            q.iter().map(Pending::remaining).sum()
        ).unwrap_or(0)
    }
    pub fn stats(&self)->QueueStats{
        let state=lock(&self.state);
        QueueStats{
            connections:state.pending.len(),pending_bytes:state.total,
            pending_messages:state.messages,closed:state.closed,
        }
    }
    /// Explicit cancellation takes the original queued native buffers
    /// out of the map under mutex, then releases their pins afterward.
    pub fn cancel(&self,token:EpollToken)->usize{
        let detached={
            let mut state=lock(&self.state);
            let queue=state.pending.remove(&token).unwrap_or_default();
            let bytes=queue.iter().map(Pending::remaining).sum::<usize>();
            state.total-=bytes;
            state.messages-=queue.len();
            queue
        };
        let count=detached.len();
        drop(detached);
        count
    }
    pub fn shutdown(&self){
        let detached={
            let mut state=lock(&self.state);
            state.closed=true;
            state.total=0;
            state.messages=0;
            std::mem::take(&mut state.pending)
        };
        drop(detached);
    }
}
impl Drop for EpollWriteQueue{
    fn drop(&mut self){self.shutdown();}
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::io::Read;
    use std::net::{TcpListener,TcpStream};
    use std::sync::Arc;
    use std::time::Duration;
    use ucell_code_lifetime::CodeImage;
    use ucell_lifecycle::ResidencyRegistry;

    #[test]
    fn partial_native_send_preserves_fifo_and_image_until_last_byte(){
        let listener=TcpListener::bind("127.0.0.1:0").unwrap();
        let client=TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut peer,_)=listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let residency=ResidencyRegistry::new();
        let id=[211u8;32];
        residency.register(Arc::new(CodeImage::new(211,id,1,()))).unwrap();
        let poll=EpollReactor::new(1,8).unwrap();
        let token=poll.register_pinned(client,EpollInterest::WRITE,
            residency.pin(id,RetainReason::NativeIo).unwrap()).unwrap();
        let queue=EpollWriteQueue::new(64,32,32,3).unwrap();
        queue.enqueue(token,b"hello".to_vec(),
            Some(residency.pin(id,RetainReason::NativeIo).unwrap())).unwrap();
        queue.enqueue(token,b"world".to_vec(),
            Some(residency.pin(id,RetainReason::NativeIo).unwrap())).unwrap();
        let lease=poll.socket(token).unwrap();
        assert_eq!(residency.pins(id),Ok(4));
        let first=queue.flush(token,&lease).unwrap();
        assert_eq!(first.written,3);
        assert_eq!(first.completed,0);
        assert_eq!(first.remaining,7);
        assert_eq!(queue.stats().pending_bytes,7);
        let second=queue.flush(token,&lease).unwrap();
        assert_eq!(second.written,3);
        assert_eq!(second.completed,1);
        assert_eq!(second.remaining,4);
        while queue.pending_bytes(token)>0{
            queue.flush(token,&lease).unwrap();
        }
        let mut bytes=[0u8;10];
        peer.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes,b"helloworld");
        assert_eq!(queue.stats().pending_messages,0);
        poll.unregister(token).unwrap();
        drop(lease);
        assert!(residency.reclaim(id));
    }
    #[test]
    fn queue_quota_rejects_without_dropping_original_native_pin(){
        let registry=ResidencyRegistry::new();
        let id=[212u8;32];
        registry.register(Arc::new(CodeImage::new(212,id,1,()))).unwrap();
        let queue=EpollWriteQueue::new(16,8,8,4).unwrap();
        let token=EpollToken{slot:1,generation:1};
        queue.enqueue(token,vec![1;8],
            Some(registry.pin(id,RetainReason::NativeIo).unwrap())).unwrap();
        let rejected=queue.enqueue(token,vec![2;8],
            Some(registry.pin(id,RetainReason::NativeIo).unwrap())).unwrap_err();
        assert_eq!(rejected.reason,QueueReject::ConnectionFull);
        assert_eq!(rejected.bytes,vec![2;8]);
        assert_eq!(registry.pins(id),Ok(2));
        drop(rejected);
        assert_eq!(registry.pins(id),Ok(1));
        assert_eq!(queue.cancel(token),1);
        assert_eq!(registry.pins(id),Ok(0));
        assert!(registry.reclaim(id));
    }
    #[test]
    fn cancel_and_shutdown_recover_all_queue_memory(){
        let queue=EpollWriteQueue::new(64,32,16,8).unwrap();
        let first=EpollToken{slot:1,generation:1};
        let second=EpollToken{slot:2,generation:1};
        queue.enqueue(first,vec![4;16],None).unwrap();
        queue.enqueue(second,vec![6;12],None).unwrap();
        assert_eq!(queue.stats().pending_bytes,28);
        assert_eq!(queue.cancel(first),1);
        assert_eq!(queue.stats().pending_bytes,12);
        queue.shutdown();
        assert_eq!(queue.stats().pending_bytes,0);
        assert_eq!(queue.stats().pending_messages,0);
        assert!(queue.stats().closed);
        assert_eq!(queue.enqueue(second,vec![1],None).unwrap_err().reason,
                   QueueReject::Closed);
    }
}
