//! Read-only bounded views. A browser connection does not keep its VM alive.
pub use super::observer_trace::{TraceEvent, TraceSession};
use super::{Owner, Service, WaitStats};
pub use crate::std_io::ObserverResource;
use std::{
    ops::Bound::{Excluded, Unbounded},
    sync::{Arc, Weak},
};
pub use ucell_table::snapshots::RowPreview;
pub struct ChildInfo {
    pub id: u64,
    pub parent: u64,
    pub current: Option<u64>,
    pub kind: u128,
    pub phase: &'static str,
    pub policy: super::RestartPolicy,
    pub strategy: &'static str,
}

#[derive(Clone)]
pub struct Handle(Weak<Owner>);
pub struct ActorInfo {
    pub id: u64,
    pub actor_type: u128,
    pub name: Option<Arc<str>>,
    pub status: &'static str,
    pub pending: Option<usize>,
    pub mailbox: Option<(usize, usize)>,
    pub version: Option<u64>,
    pub stats: Option<crate::eval::Stats>,
}
pub struct TableInfo {
    pub id: u64,
    pub owner: u64,
    pub name: Option<String>,
    pub kind: &'static str,
    pub rows: usize,
    pub bytes: usize,
    pub browse: bool,
    pub limits: (usize, usize),
    pub access: &'static str,
}
pub struct Summary {
    pub workers: usize,
    pub actors: usize,
    pub tables: usize,
    pub waits: WaitStats,
}
impl Service {
    pub fn observer(&self) -> Handle {
        Handle(Arc::downgrade(&self.owner))
    }
}
impl Handle {
    /// Snapshot only type names when the listener starts. An idle VM pays no scan.
    pub fn type_names(&self) -> std::collections::HashMap<u128, String> {
        let Some(owner) = self.0.upgrade() else {
            return Default::default();
        };
        let Some(local) = owner.env.local.get() else {
            return Default::default();
        };
        let catalog = Arc::clone(&local.catalog_lock());
        catalog
            .plans()
            .iter()
            .map(|(name, plan)| (plan.contract().actor_type_id, name.clone()))
            .collect()
    }
    pub fn trace(&self) -> Option<TraceSession> {
        Some(self.0.upgrade()?.env.trace.subscribe())
    }
    pub fn detail(
        &self,
        id: u64,
    ) -> Result<
        Option<(
            super::ActorDiagnostic,
            Arc<str>,
            Vec<(u32, usize)>,
            Vec<String>,
        )>,
        &'static str,
    > {
        let o = self.0.upgrade().ok_or("VM stopped")?;
        let actor = {
            let Ok(s) = o.state.try_lock() else {
                return Ok(None);
            };
            s.actors.get(&id).cloned().ok_or("Actor 已退出")?
        };
        let Ok(s) = actor.state.try_lock() else {
            return Ok(None);
        };
        let d = actor.diagnostic_locked(Some(&s));
        let fields = s
            .core
            .contract()
            .state
            .iter()
            .take(48)
            .map(|f| f.name.clone())
            .collect();
        Ok(Some((
            d,
            s.core.observer_name(),
            s.core.observer_queue(48),
            fields,
        )))
    }
    pub fn supervision(
        &self,
        after: Option<u64>,
        limit: usize,
    ) -> Option<((usize, usize, usize, u64, u64), Vec<ChildInfo>)> {
        let owner = self.0.upgrade()?;
        let state = owner.state.try_lock().ok()?;
        Some((
            state.life.observer_counts(),
            state.life.observer_children(after, limit.min(65)),
        ))
    }
    pub fn worker_cpu_micros(&self, start: usize, limit: usize) -> Option<Vec<Option<u64>>> {
        Some(self.0.upgrade()?.scheduler.worker_cpu_micros(start, limit))
    }
    pub fn scheduler(&self) -> Option<(usize, Vec<(usize, bool)>)> {
        Some(self.0.upgrade()?.scheduler.observer_workers())
    }
    pub fn identity(&self) -> Option<(u64, u64, usize)> {
        let o = self.0.upgrade()?;
        Some((
            o.domain,
            o.config.process.uptime().as_millis() as u64,
            o.config.max_actors,
        ))
    }
    pub fn io(&self) -> Option<Option<(crate::std_io::Stats, usize, usize, usize, usize)>> {
        let o = self.0.upgrade()?;
        let Some(io) = &o.env.io else {
            return Some(None);
        };
        let (s, c) = io.observer_stats()?;
        Some(Some((
            s,
            c.file_workers,
            c.max_inflight,
            c.request_budget,
            c.max_sockets,
        )))
    }
    pub async fn resources(
        &self,
        ports: bool,
        after: Option<u64>,
        limit: usize,
    ) -> Option<Vec<ObserverResource>> {
        let io = self.0.upgrade()?.env.io.clone();
        match io {
            Some(io) => io.observer_page(ports, after, limit).await,
            None => Some(Vec::new()),
        }
    }
    pub fn waits(&self) -> Option<WaitStats> {
        self.0.upgrade()?.waits.try_stats()
    }
    pub fn summary(&self) -> Option<Summary> {
        let owner = self.0.upgrade()?;
        let actors = owner.state.try_lock().ok()?.actors.len();
        let tables = owner.concurrent.observer_tables(None, 0)?.0;
        Some(Summary {
            workers: owner.scheduler.worker_count(),
            actors,
            tables,
            waits: owner.waits.try_stats()?,
        })
    }
    pub fn actors(&self, after: Option<u64>, limit: usize) -> Option<Vec<ActorInfo>> {
        let owner = self.0.upgrade()?;
        let page = owner
            .state
            .try_lock()
            .ok()?
            .actors
            .range((after.map_or(Unbounded, Excluded), Unbounded))
            .take(limit.min(65))
            .map(|(_, a)| Arc::clone(a))
            .collect::<Vec<_>>();
        Some(
            page.into_iter()
                .map(|a| {
                    let mut row = ActorInfo {
                        id: a.id,
                        actor_type: a.actor_type,
                        name: None,
                        status: "busy",
                        pending: None,
                        mailbox: None,
                        version: None,
                        stats: None,
                    };
                    if let Ok(s) = a.state.try_lock() {
                        let pending = a.pending_locked(&s);
                        row.pending = Some(pending);
                        row.name = Some(s.core.observer_name());
                        row.stats = Some(s.core.statistics());
                        row.mailbox = Some(s.core.observer_mailbox());
                        row.version = Some(s.core.code_image().version);
                        row.status = if s.closed {
                            "closed"
                        } else if !s.ready {
                            "starting"
                        } else if s.stopping {
                            "stopping"
                        } else if s.wait.is_some() || s.direct_receive.is_some() {
                            "waiting"
                        } else if pending > 0 {
                            "runnable"
                        } else {
                            "idle"
                        };
                    }
                    row
                })
                .collect(),
        )
    }
    pub fn tables(&self, after: Option<u64>, limit: usize) -> Option<Vec<TableInfo>> {
        self.tables_with_count(after, limit).map(|(_, v)| v)
    }
    pub fn tables_with_count(
        &self,
        after: Option<u64>,
        limit: usize,
    ) -> Option<(usize, Vec<TableInfo>)> {
        self.0
            .upgrade()?
            .concurrent
            .observer_tables(after, limit.min(65))
    }
    pub fn rows(
        &self,
        id: u64,
        cursor: u64,
        limit: usize,
        key: Option<&[u8]>,
    ) -> Result<Option<(Option<u64>, Vec<RowPreview>)>, &'static str> {
        self.0
            .upgrade()
            .ok_or("VM stopped")?
            .concurrent
            .observer_rows(id, cursor, limit, key)
    }
}
