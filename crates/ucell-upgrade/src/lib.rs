//! Actor-boundary shadow-state migration. No suspended continuation is migrated.
use std::sync::{Arc, Mutex, MutexGuard};
use std::panic::{catch_unwind, AssertUnwindSafe};
use ucell_code_lifetime::{CodeImage, CodeRegistry, RegistryError};
use ucell_schema::{decode, encode, Error as SchemaError, Schema, Value};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|err| err.into_inner())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReleasePhase {
    Discovered, Verified, Prepared, Staged, Preflight,
    Active, Migrating, Committed, Aborted,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpgradeError {
    Schema(SchemaError),
    WrongVersion,
    InvalidPhase,
    UnknownVersion,
    MigrationRejected,
    HandlerPanicked,
    MigrationPanicked,
}
impl From<SchemaError> for UpgradeError {
    fn from(e: SchemaError) -> Self { Self::Schema(e) }
}

pub struct UpgradeCoordinator {
    registry: Arc<CodeRegistry>,
    phase: Mutex<ReleasePhase>,
    target: Mutex<Option<u64>>,
}
impl UpgradeCoordinator {
    pub fn new(registry: Arc<CodeRegistry>) -> Self {
        Self { registry, phase: Mutex::new(ReleasePhase::Discovered), target: Mutex::new(None) }
    }
    pub fn phase(&self) -> ReleasePhase { *lock(&self.phase) }
    /// Verification of signed input MUST be performed by the ARB verifier
    /// prior to calling this function; this does not itself verify a package.
    pub fn prepare_verified(&self, image: CodeImage) -> Result<(), UpgradeError> {
        let mut phase = lock(&self.phase);
        if !matches!(*phase, ReleasePhase::Discovered | ReleasePhase::Committed | ReleasePhase::Aborted) {
            return Err(UpgradeError::InvalidPhase);
        }
        self.registry.stage(image).map_err(|_| UpgradeError::UnknownVersion)?;
        *phase = ReleasePhase::Prepared;
        Ok(())
    }
    pub fn preflight(&self, version: u64) -> Result<(), UpgradeError> {
        let mut phase = lock(&self.phase);
        if *phase != ReleasePhase::Prepared { return Err(UpgradeError::InvalidPhase); }
        self.registry.pin(version).map_err(|_| UpgradeError::UnknownVersion)?;
        *lock(&self.target) = Some(version);
        *phase = ReleasePhase::Preflight;
        Ok(())
    }
    pub fn activate(&self) -> Result<Arc<CodeImage>, UpgradeError> {
        let mut phase = lock(&self.phase);
        if *phase != ReleasePhase::Preflight { return Err(UpgradeError::InvalidPhase); }
        let version = (*lock(&self.target)).ok_or(UpgradeError::UnknownVersion)?;
        let current = self.registry.activate(version).map_err(|_| UpgradeError::UnknownVersion)?;
        *phase = ReleasePhase::Active;
        Ok(current)
    }
    pub fn start_migration(&self) -> Result<(), UpgradeError> {
        let mut phase = lock(&self.phase);
        if *phase != ReleasePhase::Active { return Err(UpgradeError::InvalidPhase); }
        *phase = ReleasePhase::Migrating;
        Ok(())
    }
    /// Caller supplies migration completion and health gate; neither is
    /// inferred from this API. External side effects are not rolled back.
    pub fn commit(&self, healthy: bool) -> Result<(), UpgradeError> {
        let mut phase = lock(&self.phase);
        if *phase != ReleasePhase::Migrating { return Err(UpgradeError::InvalidPhase); }
        *phase = if healthy { ReleasePhase::Committed } else { ReleasePhase::Aborted };
        Ok(())
    }
}

struct Inner {
    code: Arc<CodeImage>,
    schema: Schema,
    state: Value,
}

/// A single serial mutation boundary. Mutex serializes dispatch and migrate.
/// State is canonical data, never an untyped old-version native State*.
pub struct VersionedCell { inner: Mutex<Inner> }
impl VersionedCell {
    pub fn new(code: Arc<CodeImage>, schema: Schema, state: Value) -> Result<Self, UpgradeError> {
        if code.state_schema != schema.version { return Err(UpgradeError::WrongVersion); }
        schema.validate(&state)?;
        Ok(Self { inner: Mutex::new(Inner { code, schema, state }) })
    }
    pub fn snapshot(&self) -> Result<(u64, Vec<u8>), UpgradeError> {
        let inner = lock(&self.inner);
        Ok((inner.code.version, encode(&inner.state)?))
    }
    pub fn version(&self) -> u64 { lock(&self.inner).code.version }

    /// Handler reads/modifies a detached shadow copy. A failing handler cannot
    /// leave partially modified state, but irreversible I/O side effects are
    /// the caller's responsibility. No async/await inside this lock.
    pub fn dispatch<R, F>(&self, handler: F) -> Result<R, UpgradeError>
    where F: FnOnce(&mut Value) -> Result<R, UpgradeError> {
        let mut inner = lock(&self.inner);
        let _pin = Arc::clone(&inner.code);
        let mut next = inner.state.clone();
        let result = catch_unwind(AssertUnwindSafe(|| handler(&mut next)))
            .map_err(|_| UpgradeError::HandlerPanicked)??;
        inner.schema.validate(&next)?;
        inner.state = next;
        Ok(result)
    }

    /// Adapter may be user-supplied but must be side-effect-free. Panics are
    /// rejected without modifying state/version; SIGSEGV is not isolated.
    pub fn migrate<F>(&self, target: Arc<CodeImage>, schema: Schema, converter: F)
        -> Result<(), UpgradeError>
    where F: FnOnce(&Value) -> Result<Value, UpgradeError> {
        let mut inner = lock(&self.inner);
        if target.version == inner.code.version { return Ok(()); }
        if schema.version != target.state_schema || schema.type_id != inner.schema.type_id {
            return Err(UpgradeError::WrongVersion);
        }
        let old = decode(&encode(&inner.state)?)?;
        let new_value = catch_unwind(AssertUnwindSafe(|| converter(&old)))
            .map_err(|_| UpgradeError::MigrationPanicked)??;
        schema.validate(&new_value)?;
        // Commit uses a complete shadow value; neither version nor schema is
        // swapped until the adapter and validation both succeed.
        let old_image = std::mem::replace(&mut inner.code, target);
        let old_state = std::mem::replace(&mut inner.state, new_value);
        inner.schema = schema;
        // Old data is plain canonical data, so it has no guest drop glue.
        drop(old_state);
        drop(old_image);
        Ok(())
    }

    pub fn migrate_additive(&self, target: Arc<CodeImage>, schema: Schema)
        -> Result<(), UpgradeError> {
        let mut inner = lock(&self.inner);
        if schema.type_id != inner.schema.type_id || schema.version != target.state_schema {
            return Err(UpgradeError::WrongVersion);
        }
        let state = inner.schema.adapt(&schema, &inner.state)?;
        schema.validate(&state)?;
        inner.state = state;
        inner.schema = schema;
        inner.code = target;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use ucell_schema::{Field, Kind};
    fn schema(version: u32) -> Schema {
        let mut fields = vec![Field { id: 1, name: "gold".into(), kind: Kind::I64, default: None }];
        if version == 2 {
            fields.push(Field { id: 2, name: "energy".into(), kind: Kind::U64, default: Some(Value::U64(100)) });
        }
        Schema { type_id: 15, version, fields }
    }
    #[test]
    fn migration_preserves_gold_and_fails_atomically() {
        let v1 = Arc::new(CodeImage::new(1, [1; 32], 1, ()));
        let v2 = Arc::new(CodeImage::new(2, [2; 32], 2, ()));
        let cell = VersionedCell::new(v1, schema(1),
            Value::Record(BTreeMap::from([(1, Value::I64(10))]))).unwrap();
        assert_eq!(cell.migrate(Arc::clone(&v2), schema(2), |_| Err(UpgradeError::MigrationRejected)),
            Err(UpgradeError::MigrationRejected));
        assert_eq!(cell.version(), 1);
        cell.migrate_additive(v2, schema(2)).unwrap();
        assert_eq!(cell.version(), 2);
        assert_eq!(decode(&cell.snapshot().unwrap().1).unwrap(),
            Value::Record(BTreeMap::from([(1, Value::I64(10)), (2, Value::U64(100))])));
    }
}
