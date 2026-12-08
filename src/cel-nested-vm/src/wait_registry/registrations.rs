//! A wait ticket grows monotonically. Group its high bits so resizing a hash
//! index never copies all live registrations. Dense per-page values keep a
//! million pending waits compact. Empty and sparsely populated pages give
//! back their storage independently of a long-lived wait in another page.
use super::{FastBuildHasher, Registration, WaitTicket};
use indexmap::IndexMap;
use std::collections::{HashMap, hash_map::Entry};

const PAGE_BITS: u32 = 13;
const MASK: u64 = (1 << PAGE_BITS) - 1;

#[derive(Default)]
pub(super) struct Registrations {
    pages: HashMap<u64, IndexMap<u16, Registration, FastBuildHasher>, FastBuildHasher>,
    len: usize,
}

fn location(ticket: WaitTicket) -> (u64, u16) {
    (ticket.0 >> PAGE_BITS, (ticket.0 & MASK) as u16)
}

impl Registrations {
    pub(super) fn len(&self) -> usize {
        self.len
    }
    pub(super) fn insert(&mut self, ticket: WaitTicket, value: Registration) {
        let (id, offset) = location(ticket);
        let previous = self.pages.entry(id).or_default().insert(offset, value);
        debug_assert!(previous.is_none());
        self.len += 1;
    }
    pub(super) fn get(&self, ticket: &WaitTicket) -> Option<&Registration> {
        let (id, offset) = location(*ticket);
        self.pages.get(&id)?.get(&offset)
    }
    pub(super) fn get_mut(&mut self, ticket: &WaitTicket) -> Option<&mut Registration> {
        let (id, offset) = location(*ticket);
        self.pages.get_mut(&id)?.get_mut(&offset)
    }
    pub(super) fn remove(&mut self, ticket: WaitTicket) -> Option<Registration> {
        let (id, offset) = location(ticket);
        let Entry::Occupied(mut entry) = self.pages.entry(id) else {
            return None;
        };
        let page = entry.get_mut();
        let value = page.swap_remove(&offset)?;
        self.len -= 1;
        if page.is_empty() {
            entry.remove();
            if self.pages.len() <= 64 && self.pages.capacity() >= 4096 {
                self.pages.shrink_to_fit();
            }
        } else if page.capacity() >= 128 && page.len() <= page.capacity() / 8 {
            page.shrink_to_fit();
        }
        Some(value)
    }
    pub(super) fn iter_mut(&mut self) -> impl Iterator<Item = (WaitTicket, &mut Registration)> {
        self.pages.iter_mut().flat_map(|(id, page)| {
            let base = *id << PAGE_BITS;
            page.iter_mut()
                .map(move |(&offset, value)| (WaitTicket(base | u64::from(offset)), value))
        })
    }
}
