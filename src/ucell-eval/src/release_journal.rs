//! Persistent release transaction journal (REL-02) and anti-replay counter
//! floor store (REL-03). Every record carries a 128-bit integrity digest and
//! commits via fsynced temp-file atomic rename so power loss or mid-commit
//! crashes never corrupt committed state or allow stale counter replay.

use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn digest_hex(payload: &str) -> String {
    let bytes = ucellc_mir::value_wire::descriptor_digest(payload.as_bytes());
    let mut out = String::with_capacity(32);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub(super) fn atomic_write(path: &Path, content: &[u8]) -> Result<(), String> {
    write_atomic(path, content, false)
}

pub(super) fn atomic_write_private(path: &Path, content: &[u8]) -> Result<(), String> {
    write_atomic(path, content, true)
}

fn write_atomic(path: &Path, content: &[u8], private: bool) -> Result<(), String> {
    static TMP_NONCE: AtomicU64 = AtomicU64::new(1);
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|e| format!("create journal dir: {e}"))?;
    }
    let nonce = TMP_NONCE.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_extension(format!("tmp.{}.{nonce}", std::process::id()));
    let write_res = (|| -> Result<(), String> {
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        #[cfg(not(unix))]
        let _ = private;
        let mut file = options.open(&tmp)
            .map_err(|e| format!("open temp state file: {e}"))?;
        file.write_all(content)
            .map_err(|e| format!("write temp state file: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("sync temp state file: {e}"))?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    #[cfg(not(windows))]
    {
        if let Err(e) = fs::rename(&tmp, path) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("atomic publish state file: {e}"));
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            if let Ok(dir) = fs::File::open(parent) {
                let _ = dir.sync_all();
            }
        }
    }
    #[cfg(windows)]
    {
        // Never remove `path` before rename: deleting the existing state file
        // breaks anti-replay atomicity if the subsequent rename fails or crashes.
        let mut last_err = None;
        for attempt in 0..3 {
            match fs::rename(&tmp, path) {
                Ok(()) => {
                    last_err = None;
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    if attempt < 2 {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
            }
        }
        if let Some(e) = last_err {
            let _ = fs::remove_file(&tmp);
            return Err(format!("atomic publish state file: {e}"));
        }
    }
    Ok(())
}

/// Persistent anti-replay counter floor (REL-03).
/// Restarting a host can never lower the floor below the highest committed
/// release counter + 1. Directed rollback must therefore be re-signed with a
/// strictly higher counter >= floor.
#[derive(Clone, Debug)]
pub struct CounterStore {
    path: PathBuf,
    floor: u64,
}

impl CounterStore {
    pub fn load_or_init(dir: &Path, configured_floor: u64) -> Result<Self, String> {
        let path = dir.join("counter.state");
        let mut persisted = 0u64;
        if path.is_file() {
            let text = fs::read_to_string(&path).map_err(|e| format!("read counter store: {e}"))?;
            let mut body = None;
            let mut mac = None;
            for line in text.lines() {
                if let Some(rest) = line.strip_prefix("floor=") {
                    body = Some(rest.to_owned());
                } else if let Some(rest) = line.strip_prefix("digest=") {
                    mac = Some(rest.to_owned());
                }
            }
            let raw_floor = body.ok_or_else(|| "counter store integrity error: missing floor".to_string())?;
            let expected = digest_hex(&format!("counter:v1:{raw_floor}"));
            if mac.as_deref() != Some(expected.as_str()) {
                return Err("counter store integrity error: checksum mismatch".into());
            }
            persisted = raw_floor
                .parse::<u64>()
                .map_err(|_| "counter store integrity error: invalid floor".to_string())?;
        }
        let floor = persisted.max(configured_floor);
        let store = Self { path, floor };
        if floor > persisted || !store.path.is_file() {
            store.persist(floor)?;
        }
        Ok(store)
    }

    pub fn floor(&self) -> u64 {
        self.floor
    }

    pub fn check_counter(&self, counter: u64) -> Result<(), String> {
        if counter < self.floor {
            return Err(format!(
                "stale release counter {counter} rejected; minimum persisted floor is {}",
                self.floor
            ));
        }
        Ok(())
    }

    /// Advance the durable floor after a release commits so the same counter
    /// cannot be replayed across restarts.
    pub fn advance_after_commit(&mut self, committed_counter: u64) -> Result<u64, String> {
        self.check_counter(committed_counter)?;
        let next = committed_counter
            .checked_add(1)
            .ok_or_else(|| "release counter floor overflow".to_string())?;
        self.persist(next)?;
        self.floor = next;
        Ok(self.floor)
    }

    fn persist(&self, floor: u64) -> Result<(), String> {
        let raw = floor.to_string();
        let mac = digest_hex(&format!("counter:v1:{raw}"));
        let content = format!("floor={raw}\ndigest={mac}\n");
        atomic_write(&self.path, content.as_bytes())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TxState {
    Prepared,
    CommitDecided,
    Released,
    Aborted,
    InDoubt,
}

impl TxState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prepared => "Prepared",
            Self::CommitDecided => "CommitDecided",
            Self::Released => "Released",
            Self::Aborted => "Aborted",
            Self::InDoubt => "InDoubt",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "Prepared" => Some(Self::Prepared),
            "CommitDecided" => Some(Self::CommitDecided),
            "Released" => Some(Self::Released),
            "Aborted" => Some(Self::Aborted),
            "InDoubt" => Some(Self::InDoubt),
            _ => None,
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Released | Self::Aborted)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TxRecord {
    pub tx_id: String,
    pub release_hex: String,
    pub counter: u64,
    pub participants: Vec<String>,
    pub state: TxState,
    pub updated_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoveryAction {
    /// Crashed before commit decision: safe to abort idempotently.
    SafeAbort { tx_id: String, release_hex: String },
    /// Crashed after commit decision (or marked InDoubt): must reconcile/release
    /// the decided release and MUST NOT start a conflicting new transaction.
    ReconcileRelease {
        tx_id: String,
        release_hex: String,
        participants: Vec<String>,
    },
}

/// Persistent write-ahead transaction journal (REL-02).
#[derive(Clone, Debug)]
pub struct TxJournal {
    path: PathBuf,
    records: BTreeMap<String, TxRecord>,
}

impl TxJournal {
    pub fn open(dir: &Path) -> Result<Self, String> {
        let path = dir.join("tx-journal.log");
        let mut records = BTreeMap::new();
        if path.is_file() {
            let text = fs::read_to_string(&path).map_err(|e| format!("read tx journal: {e}"))?;
            for (idx, line) in text.lines().enumerate() {
                if line.trim().is_empty() {
                    continue;
                }
                let rec = Self::parse_line(line)
                    .map_err(|e| format!("tx journal line {} corrupt: {e}", idx + 1))?;
                records.insert(rec.tx_id.clone(), rec);
            }
        }
        Ok(Self { path, records })
    }

    fn parse_line(line: &str) -> Result<TxRecord, String> {
        let (payload, mac) = line
            .rsplit_once("|mac=")
            .ok_or_else(|| "missing integrity mac".to_string())?;
        if digest_hex(payload) != mac {
            return Err("checksum mismatch".into());
        }
        let parts: Vec<&str> = payload.split('|').collect();
        if parts.len() != 6 || parts[0] != "v1" {
            return Err("malformed record layout".into());
        }
        let tx_id = parts[1].to_owned();
        let release_hex = parts[2].to_owned();
        let counter = parts[3]
            .parse::<u64>()
            .map_err(|_| "invalid counter".to_string())?;
        let state = TxState::parse(parts[4]).ok_or_else(|| "invalid tx state".to_string())?;
        let updated_ms = parts[5]
            .split_once(';')
            .map(|(ts, _)| ts)
            .unwrap_or(parts[5])
            .parse::<u64>()
            .map_err(|_| "invalid timestamp".to_string())?;
        let participants = parts[5]
            .split_once(';')
            .map(|(_, list)| {
                if list.is_empty() {
                    Vec::new()
                } else {
                    list.split(',').map(str::to_owned).collect()
                }
            })
            .unwrap_or_default();
        Ok(TxRecord {
            tx_id,
            release_hex,
            counter,
            participants,
            state,
            updated_ms,
        })
    }

    fn format_line(rec: &TxRecord) -> String {
        let participants = rec.participants.join(",");
        let payload = format!(
            "v1|{}|{}|{}|{}|{};{}",
            rec.tx_id,
            rec.release_hex,
            rec.counter,
            rec.state.as_str(),
            rec.updated_ms,
            participants
        );
        let mac = digest_hex(&payload);
        format!("{payload}|mac={mac}")
    }

    /// Record a monotonic phase transition, rejecting conflicting terminal
    /// decisions (e.g., Abort after Released, or Commit after Aborted).
    pub fn record_transition(
        &mut self,
        tx_id: &str,
        release_hex: &str,
        counter: u64,
        participants: Vec<String>,
        next_state: TxState,
    ) -> Result<TxRecord, String> {
        if let Some(existing) = self.records.get(tx_id) {
            if existing.release_hex != release_hex {
                return Err("tx journal identity mismatch: release differs".into());
            }
            if existing.state == next_state {
                // Idempotent replay of the exact same state.
                return Ok(existing.clone());
            }
            if existing.state.is_terminal() {
                return Err(format!(
                    "conflicting terminal tx decision: cannot move {} from {:?} to {:?}",
                    tx_id, existing.state, next_state
                ));
            }
            if existing.state == TxState::CommitDecided && next_state == TxState::Aborted {
                return Err("cannot abort a transaction after CommitDecided".into());
            }
        } else if self.has_unresolved_commit() && next_state == TxState::Prepared {
            return Err("cannot begin a new transaction while an InDoubt/CommitDecided transaction awaits reconciliation".into());
        }

        let rec = TxRecord {
            tx_id: tx_id.to_owned(),
            release_hex: release_hex.to_owned(),
            counter,
            participants,
            state: next_state,
            updated_ms: now_ms(),
        };
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create journal dir: {e}"))?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| format!("open tx journal: {e}"))?;
        writeln!(file, "{}", Self::format_line(&rec))
            .map_err(|e| format!("append tx journal: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("sync tx journal: {e}"))?;
        self.records.insert(tx_id.to_owned(), rec.clone());
        Ok(rec)
    }

    pub fn get(&self, tx_id: &str) -> Option<&TxRecord> {
        self.records.get(tx_id)
    }

    pub fn has_unresolved_commit(&self) -> bool {
        self.records
            .values()
            .any(|r| matches!(r.state, TxState::CommitDecided | TxState::InDoubt))
    }

    /// Inspect non-terminal transactions after a restart and return exact
    /// recovery actions.
    pub fn pending_recovery(&self) -> Vec<RecoveryAction> {
        let mut actions = Vec::new();
        for rec in self.records.values() {
            match rec.state {
                TxState::Prepared => actions.push(RecoveryAction::SafeAbort {
                    tx_id: rec.tx_id.clone(),
                    release_hex: rec.release_hex.clone(),
                }),
                TxState::CommitDecided | TxState::InDoubt => {
                    actions.push(RecoveryAction::ReconcileRelease {
                        tx_id: rec.tx_id.clone(),
                        release_hex: rec.release_hex.clone(),
                        participants: rec.participants.clone(),
                    })
                }
                TxState::Released | TxState::Aborted => {}
            }
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/release-journal-tests")
            .join(format!("{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rel02_crash_before_commit_recovers_to_safe_abort() {
        let dir = temp_dir("crash-before-commit");
        {
            let mut j = TxJournal::open(&dir).unwrap();
            j.record_transition(
                "tx-1",
                "aabbcc",
                1,
                vec!["n1@svc".into(), "n2@svc".into()],
                TxState::Prepared,
            )
            .unwrap();
        }
        // Simulate restart
        let mut j = TxJournal::open(&dir).unwrap();
        assert_eq!(
            j.pending_recovery(),
            vec![RecoveryAction::SafeAbort {
                tx_id: "tx-1".into(),
                release_hex: "aabbcc".into(),
            }]
        );
        j.record_transition(
            "tx-1",
            "aabbcc",
            1,
            vec!["n1@svc".into(), "n2@svc".into()],
            TxState::Aborted,
        )
        .unwrap();
        assert!(j.pending_recovery().is_empty());
        // Conflicting commit after abort must fail closed
        assert!(j
            .record_transition("tx-1", "aabbcc", 1, vec![], TxState::Released)
            .is_err());
    }

    #[test]
    fn rel02_crash_after_commit_recovers_as_in_doubt_and_blocks_new_tx() {
        let dir = temp_dir("crash-after-commit");
        {
            let mut j = TxJournal::open(&dir).unwrap();
            j.record_transition("tx-2", "112233", 2, vec!["n1@svc".into()], TxState::Prepared)
                .unwrap();
            j.record_transition(
                "tx-2",
                "112233",
                2,
                vec!["n1@svc".into()],
                TxState::CommitDecided,
            )
            .unwrap();
        }
        let mut j = TxJournal::open(&dir).unwrap();
        assert!(j.has_unresolved_commit());
        assert_eq!(
            j.pending_recovery(),
            vec![RecoveryAction::ReconcileRelease {
                tx_id: "tx-2".into(),
                release_hex: "112233".into(),
                participants: vec!["n1@svc".into()],
            }]
        );
        // Cannot start a conflicting new transaction while CommitDecided is unresolved
        assert!(j
            .record_transition("tx-3", "445566", 3, vec!["n1@svc".into()], TxState::Prepared)
            .is_err());
        // Cannot abort after CommitDecided
        assert!(j
            .record_transition("tx-2", "112233", 2, vec!["n1@svc".into()], TxState::Aborted)
            .is_err());
        // Reconciling to Released succeeds and is idempotent on replay
        j.record_transition("tx-2", "112233", 2, vec!["n1@svc".into()], TxState::Released)
            .unwrap();
        j.record_transition("tx-2", "112233", 2, vec!["n1@svc".into()], TxState::Released)
            .unwrap();
        assert!(j.pending_recovery().is_empty());
    }

    #[test]
    fn rel02_corrupt_journal_line_fails_closed() {
        let dir = temp_dir("corrupt-wal");
        {
            let mut j = TxJournal::open(&dir).unwrap();
            j.record_transition("tx-9", "deadbeef", 1, vec!["n1@svc".into()], TxState::Prepared)
                .unwrap();
        }
        let mut f = OpenOptions::new()
            .append(true)
            .open(dir.join("tx-journal.log"))
            .unwrap();
        writeln!(f, "v1|tx-9|deadbeef|1|Released|999;n1@svc|mac=00000000000000000000000000000000")
            .unwrap();
        assert!(TxJournal::open(&dir).is_err());
    }

    #[test]
    fn failed_counter_write_can_be_retried() {
        let dir = temp_dir("counter-retry");
        let mut store = CounterStore::load_or_init(&dir, 1).unwrap();
        let path = store.path.clone();
        store.path = dir.clone(); // A directory cannot be replaced by a state file.
        assert!(store.advance_after_commit(7).is_err());
        assert_eq!(store.floor(), 1);
        store.path = path;
        assert_eq!(store.advance_after_commit(7).unwrap(), 8);
        assert_eq!(CounterStore::load_or_init(&dir, 1).unwrap().floor(), 8);
    }

    #[test]
    fn rel03_persistent_counter_rejects_replay_and_allows_resigned_rollback() {
        let dir = temp_dir("counter-floor");
        {
            let mut store = CounterStore::load_or_init(&dir, 1).unwrap();
            assert_eq!(store.floor(), 1);
            assert!(store.check_counter(1).is_ok());
            assert_eq!(store.advance_after_commit(5).unwrap(), 6);
        }
        // Restart with lower configured floor (1): persisted floor (6) MUST win!
        let mut restarted = CounterStore::load_or_init(&dir, 1).unwrap();
        assert_eq!(restarted.floor(), 6);
        // Replaying old counter 5 or 1 is rejected
        assert!(restarted.check_counter(5).is_err());
        assert!(restarted.check_counter(1).is_err());
        // Directed rollback re-signed with strictly higher counter 6 succeeds
        assert!(restarted.check_counter(6).is_ok());
        assert_eq!(restarted.advance_after_commit(6).unwrap(), 7);
    }
}
