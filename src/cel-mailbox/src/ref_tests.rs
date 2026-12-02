//! Ref/FIFO/rollback regression sources, retained for concentrated execution.
use super::*;
fn r(serial:u64)->Reference{Reference::from_parts([1,2,serial]).unwrap()}
#[test]
fn contains_tag_follows_claim_custody_and_final_commit(){
 let mailbox=Arc::new(RefMailbox::new(4));assert!(!mailbox.contains_tag(r(1)));
 mailbox.try_send(r(1),7).unwrap();assert!(mailbox.contains_tag(r(1)));
 let claim=mailbox.try_claim(r(1)).unwrap().unwrap();assert!(mailbox.contains_tag(r(1)));drop(claim);
 assert!(mailbox.contains_tag(r(1)));assert_eq!(mailbox.try_claim(r(1)).unwrap().unwrap().commit(),7);assert!(!mailbox.contains_tag(r(1)));
}

#[test]
fn exact_ref_receive_preserves_unmatched_and_same_ref_fifo(){
 let mailbox=RefMailbox::new(8);
 for (reference,value) in [(r(1),10),(r(2),20),(r(1),30),(r(3),40)]{mailbox.try_send(reference,value).unwrap();}
 assert_eq!(mailbox.try_recv_tag(r(2)),Ok(Some(20)));
 assert_eq!(mailbox.try_recv_tag(r(1)),Ok(Some(10)));
 assert_eq!(mailbox.try_recv_any(),Ok(Some((r(1),30))));
 assert_eq!(mailbox.try_recv_any(),Ok(Some((r(3),40))));
}
#[test]
fn ref_selection_chooses_global_oldest_not_clause_order(){
 let mailbox=RefMailbox::new(8);
 for (reference,value) in [(r(9),1),(r(2),2),(r(9),3),(r(4),4)]{mailbox.try_send(reference,value).unwrap();}
 assert_eq!(mailbox.try_recv_select(&[r(4),r(2),r(9)]),Ok(Some((r(9),1))));
 assert_eq!(mailbox.try_recv_select_batch(&[r(9),r(4),r(2),r(9)],8).unwrap(),vec![(r(2),2),(r(9),3),(r(4),4)]);
}
#[test]
fn dropping_a_receive_claim_restores_original_position_and_capacity(){
 let mailbox=Arc::new(RefMailbox::new(4));
 for (reference,value) in [(r(1),10),(r(2),20),(r(1),30)]{mailbox.try_send(reference,value).unwrap();}
 let claim=mailbox.try_claim(r(1)).unwrap().unwrap();let sequence=claim.sequence();
 assert_eq!(mailbox.try_recv_tag(r(1)),Ok(None));assert_eq!(mailbox.claimed(),1);
 mailbox.try_send(r(3),40).unwrap();assert_eq!(mailbox.available_capacity(),0);
 assert_eq!(mailbox.try_recv_tag(r(2)),Ok(Some(20)));
 drop(claim);
 let again=mailbox.try_claim_select(&[r(3),r(1)]).unwrap().unwrap();
 assert_eq!(again.sequence(),sequence);assert_eq!(again.commit(),10);
 assert_eq!(mailbox.try_recv_any(),Ok(Some((r(1),30))));
 assert_eq!(mailbox.try_recv_any(),Ok(Some((r(3),40))));
}
#[test]
fn handoff_is_atomic_while_a_receive_is_reserved(){
 let source=Arc::new(RefMailbox::new(4));let target=RefMailbox::new(4);
 source.try_send(r(1),1).unwrap();source.try_send(r(2),2).unwrap();
 let claim=source.try_claim(r(1)).unwrap().unwrap();
 assert_eq!(source.try_handoff_to(&target),Err(HandoffError::Busy));assert_eq!(source.len(),2);assert_eq!(target.len(),0);
 drop(claim);assert_eq!(source.try_handoff_to(&target),Ok(2));
 assert_eq!(target.try_recv_any_batch(4).unwrap(),vec![(r(1),1),(r(2),2)]);
}
#[test]
fn closed_mailbox_keeps_reserved_head_until_commit_or_release(){
 let mailbox=Arc::new(RefMailbox::new(2));mailbox.try_send(r(1),7).unwrap();
 let claim=mailbox.try_claim(r(1)).unwrap().unwrap();mailbox.close();
 assert_eq!(mailbox.try_recv_tag(r(1)),Ok(None));drop(claim);
 assert_eq!(mailbox.try_recv_tag(r(1)),Ok(Some(7)));assert_eq!(mailbox.try_recv_tag(r(1)),Err(RecvError::Closed));
}
#[test]
fn large_unmatched_backlog_does_not_change_selected_fifo(){
 struct NoClone(u64);
 let mailbox=RefMailbox::new(20_004);
 for serial in 1..=20_000{assert!(mailbox.try_send(r(serial),NoClone(serial)).is_ok());}
 assert!(mailbox.try_send(r(20_001),NoClone(90)).is_ok());assert!(mailbox.try_send(r(20_001),NoClone(91)).is_ok());
 assert_eq!(mailbox.try_recv_tag(r(20_001)).unwrap().unwrap().0,90);
 assert_eq!(mailbox.try_recv_tag(r(20_001)).unwrap().unwrap().0,91);
 assert_eq!(mailbox.len(),20_000);assert_eq!(mailbox.try_recv_any().unwrap().unwrap().1.0,1);
}
#[test]
fn reference_allocation_is_unique_across_threads(){
 let workers=(0..8).map(|_|std::thread::spawn(||(0..1000).map(|_|Reference::fresh().unwrap()).collect::<Vec<_>>())).collect::<Vec<_>>();
 let all=workers.into_iter().flat_map(|worker|worker.join().unwrap()).collect::<HashSet<_>>();assert_eq!(all.len(),8000);
 assert!(Reference::from_parts([0,0,1]).is_err());assert!(Reference::from_parts([1,2,0]).is_err());
}
#[test]
fn retiring_a_claimed_mailbox_drops_payload_outside_its_lock(){
 struct Probe{mailbox:std::sync::Weak<RefMailbox<Probe>>,drops:Arc<std::sync::atomic::AtomicUsize>}
 impl Drop for Probe{fn drop(&mut self){if let Some(mailbox)=self.mailbox.upgrade(){assert!(mailbox.state.try_lock().is_ok());}self.drops.fetch_add(1,std::sync::atomic::Ordering::SeqCst);}}
 let mailbox=Arc::new(RefMailbox::new(1));let drops=Arc::new(std::sync::atomic::AtomicUsize::new(0));
 assert!(mailbox.try_send(r(1),Probe{mailbox:Arc::downgrade(&mailbox),drops:Arc::clone(&drops)}).is_ok());
 let claim=mailbox.try_claim(r(1)).unwrap().unwrap();assert!(mailbox.close_and_take_pending().is_empty());
 assert_eq!(drops.load(std::sync::atomic::Ordering::SeqCst),0);drop(claim);
 assert_eq!(drops.load(std::sync::atomic::Ordering::SeqCst),1);
}
