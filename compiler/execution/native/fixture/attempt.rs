// Request-bound construction custody. This is a terminal accounting owner, not
// a plan seal, replay claim, or permission to call a native product.
use std::{
    alloc::{alloc, Layout},
    cell::RefCell,
    mem::size_of,
    sync::atomic::{AtomicU64, Ordering},
};

use super::super::super::{CheckedExecutable, ErrorKind, ExecutionError};
use super::Fixture;
#[cfg(test)]
use crate::execution::contract::Contract;
use crate::hir::FunctionId;
use crate::lexer::Span;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Unissued,
    Active,
    Closed,
}

// Request and attempt IDs are distinct, including across separate requests.
// Exhaustion fails closed without wrapping or reusing a prior identity.
static NEXT_LIFECYCLE_ID: AtomicU64 = AtomicU64::new(1);

fn issue_identity(exhausted: &'static str) -> Result<u64, ExecutionError> {
    NEXT_LIFECYCLE_ID
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |current| {
            current.checked_add(1)
        })
        .map_err(|_| ExecutionError::integrity(exhausted))
}

#[derive(Clone, Copy)]
enum StaticKind {
    Integrity(&'static str),
    Host(&'static str),
    Limit(&'static str),
}
#[derive(Clone, Copy)]
struct FirstFailure {
    kind: StaticKind,
    origin: Span,
    expression: Option<Span>,
}
impl FirstFailure {
    fn from_error(error: ExecutionError) -> Self {
        let kind = match (error.trace.is_empty(), error.kind) {
            (true, ErrorKind::Integrity(message)) => StaticKind::Integrity(message),
            (true, ErrorKind::Host(message)) => StaticKind::Host(message),
            (true, ErrorKind::ConfiguredLimit(message)) => StaticKind::Limit(message),
            // N1 construction uses compact errors. An unexpected dynamic
            // diagnostic is explicitly rejected; cloning its String/trace
            // after failure would allocate without an available account.
            _ => StaticKind::Integrity("N1 unaccountable error shape"),
        };
        Self {
            kind,
            origin: error.origin,
            expression: error.expression,
        }
    }
    fn error(self) -> ExecutionError {
        let kind = match self.kind {
            StaticKind::Integrity(message) => ErrorKind::Integrity(message),
            StaticKind::Host(message) => ErrorKind::Host(message),
            StaticKind::Limit(message) => ErrorKind::ConfiguredLimit(message),
        };
        let mut error = ExecutionError::new(kind, self.origin);
        error.expression = self.expression;
        error
    }
}

#[derive(Clone, Copy)]
#[cfg_attr(not(test), allow(dead_code))] // Retained for private terminal diagnostics.
struct TerminalSummary {
    id: u64,
    failure: Option<FirstFailure>,
    work_spent: usize,
    cleanup_spent: usize,
    storage_peak: usize,
}

struct Record {
    phase: Phase,
    id: u64,
    work_initial: usize,
    work_left: usize,
    storage_left: usize,
    storage_live: usize,
    storage_peak: usize,
    cleanup_reserved: usize,
    cleanup_left: usize,
    cleanup_spent: usize,
    first: Option<FirstFailure>,
    generation: u64,
    terminal_through: u64,
    #[cfg(test)]
    compute_step_body_started: u8,
    #[cfg(test)]
    construction_denial: Option<ConstructionDenial>,
    #[cfg(test)]
    cleanup_events: [Option<CleanupEvent>; 24],
    #[cfg(test)]
    cleanup_events_len: usize,
    first_terminal: Option<TerminalSummary>,
    last_terminal: Option<TerminalSummary>,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution::native) struct ConstructionDenial {
    pub(in crate::execution::native) resource: &'static str,
    pub(in crate::execution::native) requested: usize,
    pub(in crate::execution::native) available: usize,
    pub(in crate::execution::native) live: usize,
    pub(in crate::execution::native) peak: usize,
    pub(in crate::execution::native) reserved: usize,
    pub(in crate::execution::native) site: &'static std::panic::Location<'static>,
}

/// One scope's actual drop order and accounting. Recorded only in the test
/// build, and only as plain scalars: it stores no owner and charges no work.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::execution::native) struct CleanupEvent {
    pub(in crate::execution::native) reserved: usize,
    pub(in crate::execution::native) allocations: usize,
    pub(in crate::execution::native) bytes: usize,
    pub(in crate::execution::native) destroyed: bool,
}
impl Record {
    fn new() -> Self {
        Self {
            phase: Phase::Unissued,
            id: 0,
            work_initial: 0,
            work_left: 0,
            storage_left: 0,
            storage_live: 0,
            storage_peak: 0,
            cleanup_reserved: 0,
            cleanup_left: 0,
            cleanup_spent: 0,
            first: None,
            generation: 0,
            terminal_through: 0,
            #[cfg(test)]
            compute_step_body_started: 0,
            #[cfg(test)]
            construction_denial: None,
            #[cfg(test)]
            cleanup_events: [None; 24],
            #[cfg(test)]
            cleanup_events_len: 0,
            first_terminal: None,
            last_terminal: None,
        }
    }
    #[cfg(test)]
    fn storage_snapshot(&self) -> (usize, usize, usize, usize) {
        (
            self.storage_live,
            self.storage_peak,
            self.storage_left,
            self.cleanup_spent,
        )
    }
    fn fail(&mut self, error: ExecutionError) -> ExecutionError {
        if self.first.is_none() {
            self.first = Some(FirstFailure::from_error(error));
        }
        self.first.unwrap().error()
    }
    fn close(&mut self) {
        self.phase = Phase::Closed;
        self.terminal_through = self.generation;
        let terminal = TerminalSummary {
            id: self.id,
            failure: self.first,
            work_spent: self.work_initial - self.work_left,
            cleanup_spent: self.cleanup_spent,
            storage_peak: self.storage_peak,
        };
        self.first_terminal.get_or_insert(terminal);
        self.last_terminal = Some(terminal);
    }
}

/// Owns the authentic fixture and the issuer for one selected root. Fixture
/// preparation alone cannot start or replace an attempt in this request.
pub(in crate::execution::native) struct Request {
    fixture: Fixture,
    root: FunctionId,
    id: u64,
    attempt: RefCell<Record>,
}

/// One trap-only issuer borrowing the original fixture.
#[cfg(test)]
pub(in crate::execution::native) struct TrapRequest<'a> {
    fixture: &'a Fixture,
    profile: super::super::trap_plan_static::Profile,
    id: u64,
    attempt: RefCell<Record>,
}

struct RequestBinding<'a> {
    fixture: &'a Fixture,
    record: &'a RefCell<Record>,
    root: FunctionId,
    request_id: u64,
}

/// The request retains its terminal record after the borrowed attempt ends.
/// Only an owned request can issue again after a reconciled prior lifecycle.
pub(in crate::execution) struct Attempt<'a> {
    binding: RequestBinding<'a>,
    id: u64,
    #[cfg(test)]
    generation: u64,
    #[cfg(test)]
    storage_initial: usize,
}

/// Must be declared before the temporary allocations it covers, so those
/// objects drop first on both normal return and `?` propagation. Every unit
/// of cleanup is prepaid before the corresponding allocation is attempted.
pub(in crate::execution) struct CleanupScope<'b, 'a> {
    attempt: &'b Attempt<'a>,
    reserved: usize,
    bytes: usize,
    allocations: usize,
    destroyed: bool,
}
// Scope operations are dormant in the ordinary library until an admitted caller exists.
#[cfg_attr(not(test), allow(dead_code))]
impl<'b, 'a> CleanupScope<'b, 'a> {
    pub(in crate::execution) fn require_attempt(
        &self,
        attempt: &Attempt<'_>,
    ) -> Result<(), ExecutionError> {
        if !std::ptr::eq(self.attempt, attempt) {
            return Err(ExecutionError::integrity("N1 foreign cleanup account"));
        }
        Ok(())
    }
    pub(in crate::execution) fn reserve_allocation(
        &mut self,
        units: usize,
    ) -> Result<(), ExecutionError> {
        let next = self
            .reserved
            .checked_add(units)
            .ok_or_else(|| self.attempt.fail(limit("N1 cleanup count overflow")))?;
        self.attempt.reserve_cleanup(units)?;
        self.reserved = next;
        Ok(())
    }
    fn preflight_bytes(&self, attempt: &Attempt<'_>, bytes: usize) -> Result<(), ExecutionError> {
        self.require_attempt(attempt)?;
        self.bytes
            .checked_add(bytes)
            .ok_or_else(|| attempt.fail(limit("N1 scoped storage overflow")))?;
        self.allocations
            .checked_add(1)
            .ok_or_else(|| attempt.fail(limit("N1 allocation count overflow")))?;
        Ok(())
    }
    fn register_bytes(&mut self, bytes: usize) {
        // preflight_bytes ran before allocation; no fallible work follows the
        // allocator between that check and this private registration.
        self.bytes += bytes;
        self.allocations += 1;
    }
    /// Called only after the scope's owned objects have actually been
    /// destroyed. An unproved scope drop leaves storage charged and terminal.
    fn destroyed(mut self) {
        self.destroyed = true;
    }
    /// No target account is supplied: the owned Contract and its allocation
    /// ledger are destroyed and released through the scope's original owner.
    /// # Safety
    /// All allocations registered to this scope must belong to `contract`,
    /// or have been destroyed by failed extraction before passing `None`.
    #[cfg(test)]
    pub(in crate::execution::native) unsafe fn destroy_contract(
        self,
        contract: Option<Contract<'a>>,
    ) {
        drop(contract);
        self.destroyed();
    }
}
impl Drop for CleanupScope<'_, '_> {
    fn drop(&mut self) {
        #[cfg(test)]
        self.attempt.note_cleanup(CleanupEvent {
            reserved: self.reserved,
            allocations: self.allocations,
            bytes: self.bytes,
            destroyed: self.destroyed,
        });
        let actually_destroyed = if self.destroyed { self.allocations } else { 0 };
        if let Err(error) = self.attempt.cleanup(self.reserved, actually_destroyed) {
            // Drop cannot return an error, but the first failure is stored in
            // the durable record and finish_closed observes it before success.
            self.attempt.fail(error);
        }
        if !self.destroyed && self.bytes != 0 {
            self.attempt
                .fail(ExecutionError::integrity("N1 destruction not established"));
        } else if let Err(error) = self.attempt.release_destroyed(self.bytes) {
            // Even exhausted cleanup releases proven-destroyed storage; the
            // first failure remains sticky, and paid work is not refunded.
            self.attempt.fail(error);
        }
    }
}

/// A checked temporary result and the account for its allocations.
#[cfg(test)]
pub(in crate::execution::native) struct Temporary<'b, 'a, T> {
    value: Option<T>,
    cleanup: Option<CleanupScope<'b, 'a>>,
}

#[cfg(test)]
impl<T> Temporary<'_, '_, T> {
    pub(in crate::execution::native) fn get(&self) -> &T {
        self.value.as_ref().expect("live temporary value")
    }
}

#[cfg(test)]
impl<T> Drop for Temporary<'_, '_, T> {
    fn drop(&mut self) {
        drop(self.value.take());
        if let Some(cleanup) = self.cleanup.take() {
            cleanup.destroyed();
        }
    }
}

fn limit(label: &'static str) -> ExecutionError {
    ExecutionError::new(
        ErrorKind::ConfiguredLimit(label),
        super::super::super::START,
    )
}
fn host(label: &'static str) -> ExecutionError {
    ExecutionError::new(ErrorKind::Host(label), super::super::super::START)
}

impl Request {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::execution::native) fn new(
        fixture: Fixture,
        root: FunctionId,
    ) -> Result<Self, ExecutionError> {
        if !matches!(root.0, 2 | 3 | 4 | 6) {
            return Err(ExecutionError::integrity("N1 request root"));
        }
        Ok(Self {
            fixture,
            root,
            id: issue_identity("N1 request identity overflow")?,
            attempt: RefCell::new(Record::new()),
        })
    }

    pub(in crate::execution::native) fn fixture(&self) -> &Fixture {
        &self.fixture
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::execution::native) fn identity(&self) -> u64 {
        self.id
    }

    // The ordinary library has no construction caller while admission is closed.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::execution::native) fn begin_attempt(
        &self,
        work: usize,
        storage: usize,
    ) -> Result<Attempt<'_>, ExecutionError> {
        self.begin_with_cleanup(work, storage, work)
    }
    fn begin_with_cleanup(
        &self,
        work: usize,
        storage: usize,
        cleanup_limit: usize,
    ) -> Result<Attempt<'_>, ExecutionError> {
        Attempt::begin(
            RequestBinding {
                fixture: &self.fixture,
                record: &self.attempt,
                root: self.root,
                request_id: self.id,
            },
            work,
            storage,
            cleanup_limit,
        )
    }
    #[cfg(test)]
    pub(in crate::execution::native) fn attempt_snapshot(&self) -> (usize, usize, bool, bool) {
        let record = self.attempt.borrow();
        (
            record.work_left,
            record.storage_left,
            record.first.is_some(),
            record.phase == Phase::Closed,
        )
    }
    #[cfg(test)]
    pub(in crate::execution::native) fn attempt_storage_snapshot(
        &self,
    ) -> (usize, usize, usize, usize) {
        self.attempt.borrow().storage_snapshot()
    }
}

// Read-only receipts for the entry-only trap tests. They carry no live owners.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution::native) struct TrapEntryObservation {
    pub request_id: u64,
    pub attempt_id: u64,
    pub generation: u64,
    pub terminal_through: u64,
    pub phase: &'static str,
    pub work_initial: usize,
    pub work_left: usize,
    pub storage: (usize, usize, usize, usize),
    pub cleanup_reserved: usize,
    pub cleanup_left: usize,
    pub first: Option<ExecutionError>,
    pub has_denial: bool,
    pub compute_step_body_started: u8,
    pub first_terminal: Option<TrapEntryTerminal>,
    pub last_terminal: Option<TrapEntryTerminal>,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::execution::native) struct TrapEntryTerminal {
    pub id: u64,
    pub failure: Option<ExecutionError>,
    pub work_spent: usize,
    pub cleanup_spent: usize,
    pub storage_peak: usize,
}

#[cfg(test)]
impl TrapEntryTerminal {
    fn observe(summary: TerminalSummary) -> Self {
        Self {
            id: summary.id,
            failure: summary.failure.map(FirstFailure::error),
            work_spent: summary.work_spent,
            cleanup_spent: summary.cleanup_spent,
            storage_peak: summary.storage_peak,
        }
    }
}

#[cfg(test)]
impl TrapRequest<'_> {
    pub(in crate::execution::native) fn entry_observation(&self) -> TrapEntryObservation {
        let record = self.attempt.borrow();
        TrapEntryObservation {
            request_id: self.id,
            attempt_id: record.id,
            generation: record.generation,
            terminal_through: record.terminal_through,
            phase: match record.phase {
                Phase::Unissued => "unissued",
                Phase::Active => "active",
                Phase::Closed => "closed",
            },
            work_initial: record.work_initial,
            work_left: record.work_left,
            storage: record.storage_snapshot(),
            cleanup_reserved: record.cleanup_reserved,
            cleanup_left: record.cleanup_left,
            first: record.first.map(FirstFailure::error),
            has_denial: record.construction_denial.is_some(),
            compute_step_body_started: record.compute_step_body_started,
            first_terminal: record.first_terminal.map(TrapEntryTerminal::observe),
            last_terminal: record.last_terminal.map(TrapEntryTerminal::observe),
        }
    }

    /// Ordered record of every scope drop, innermost first. Host-side copy only.
    pub(in crate::execution::native) fn cleanup_events(&self) -> Vec<CleanupEvent> {
        let record = self.attempt.borrow();
        record.cleanup_events[..record.cleanup_events_len]
            .iter()
            .map(|event| event.expect("recorded cleanup event"))
            .collect()
    }
}

#[cfg(test)]
impl<'a> TrapRequest<'a> {
    pub(in crate::execution::native) fn new(
        fixture: &'a Fixture,
        profile: super::super::trap_plan_static::Profile,
    ) -> Result<Self, ExecutionError> {
        if profile != super::super::trap_plan_static::PROFILE {
            return Err(ExecutionError::integrity(
                "N1 trap custody selected profile",
            ));
        }
        Ok(Self {
            fixture,
            profile,
            id: issue_identity("N1 request identity overflow")?,
            attempt: RefCell::new(Record::new()),
        })
    }

    pub(in crate::execution::native) fn profile(&self) -> super::super::trap_plan_static::Profile {
        self.profile
    }

    pub(in crate::execution::native) fn begin_attempt(
        &self,
        work: usize,
        storage: usize,
    ) -> Result<Attempt<'_>, ExecutionError> {
        if self.attempt.borrow().phase != Phase::Unissued {
            return Err(ExecutionError::integrity("N1 trap request already issued"));
        }
        Attempt::begin(
            RequestBinding {
                fixture: self.fixture,
                record: &self.attempt,
                root: FunctionId(3),
                request_id: self.id,
            },
            work,
            storage,
            work,
        )
    }

    /// The caller prepays this identity comparison. A crossed attempt leaves
    /// both issuer records untouched.
    pub(in crate::execution::native) fn require_attempt(
        &self,
        attempt: &Attempt<'_>,
    ) -> Result<(), ExecutionError> {
        if !std::ptr::eq(attempt.record(), &self.attempt)
            || !std::ptr::eq(attempt.binding.fixture, self.fixture)
            || attempt.request_identity() != self.id
            || attempt.root() != FunctionId(3)
            || attempt.generation != self.attempt.borrow().generation
        {
            return Err(ExecutionError::integrity("N1 foreign trap attempt"));
        }
        attempt.ready()
    }

    pub(in crate::execution::native) fn attempt_storage_snapshot(
        &self,
    ) -> (usize, usize, usize, usize) {
        self.attempt.borrow().storage_snapshot()
    }
}

impl<'a> Attempt<'a> {
    fn begin(
        binding: RequestBinding<'a>,
        work: usize,
        storage: usize,
        cleanup_limit: usize,
    ) -> Result<Self, ExecutionError> {
        let mut record = binding.record.borrow_mut();
        if record.phase == Phase::Active {
            return Err(ExecutionError::integrity("N1 attempt still active"));
        }
        if record.phase == Phase::Closed
            && (record.storage_live != 0
                || record.cleanup_reserved != 0
                || record.terminal_through != record.generation)
        {
            return Err(ExecutionError::integrity("N1 prior attempt unreconciled"));
        }
        let generation = record
            .generation
            .checked_add(1)
            .ok_or_else(|| ExecutionError::integrity("N1 issuer generation overflow"))?;
        let id = issue_identity("N1 attempt identity overflow")?;
        record.phase = Phase::Active;
        record.generation = generation;
        record.id = id;
        record.work_initial = work;
        record.work_left = work;
        record.storage_left = storage;
        record.storage_live = 0;
        record.storage_peak = 0;
        record.first = None;
        #[cfg(test)]
        {
            record.compute_step_body_started = 0;
            record.construction_denial = None;
        }
        record.cleanup_reserved = 0;
        record.cleanup_left = cleanup_limit;
        record.cleanup_spent = 0;
        // Reserve the mandatory terminal bookkeeping transition before any
        // fallible validation or allocation. It remains paid after failure.
        if work == 0 {
            let error = record.fail(limit("N1 attempt cleanup"));
            record.close();
            return Err(error);
        }
        record.work_left -= 1;
        record.cleanup_reserved = 1;
        Ok(Self {
            binding,
            id,
            #[cfg(test)]
            generation,
            #[cfg(test)]
            storage_initial: storage,
        })
    }
}

/// The diagnostic construction entry. The retained request issues a
/// terminal attempt before admission, extraction, validation, or plan work.
/// The admitted contract and partial plan are dropped before cleanup is
/// reconciled, and successful local work stops without minting authority.
#[cfg(test)]
pub(in crate::execution::native) fn run_accounted_slice(
    request: &Request,
    work: usize,
    storage: usize,
) -> Result<(), ExecutionError> {
    run_accounted_slice_with_cleanup(request, work, storage, work)
}

// The same source entry with a specifically bounded cleanup allowance. The
// ordinary entry derives that bound from the issued work limit; focused
// controls can exercise the exact disposal boundary without altering source.
#[cfg(test)]
fn run_accounted_slice_with_cleanup(
    request: &Request,
    work: usize,
    storage: usize,
    cleanup_limit: usize,
) -> Result<(), ExecutionError> {
    let attempt = request.begin_with_cleanup(work, storage, cleanup_limit)?;
    let result = (|| {
        let admitted = super::super::admit::admit_accounted(&attempt)?;
        // The admitted owner drops at this scope exit. Preserve a plan
        // failure before its retained Contract cleanup can also fail.
        super::super::plan::lower_accounted(&admitted).map_err(|error| attempt.fail(error))
    })();
    match result {
        Ok(()) => attempt.finish_closed(),
        Err(error) => Err(attempt.fail(error)),
    }
}

#[cfg(test)]
fn checked_work_spent(work_initial: usize, work_left: usize) -> Option<usize> {
    work_initial.checked_sub(work_left)
}

// Accounting operations are dormant in the ordinary library until an admitted caller exists.
#[cfg_attr(not(test), allow(dead_code))]
impl<'a> Attempt<'a> {
    pub(in crate::execution) fn cleanup_scope<'s>(&'s self) -> CleanupScope<'s, 'a> {
        CleanupScope {
            attempt: self,
            reserved: 0,
            bytes: 0,
            allocations: 0,
            destroyed: false,
        }
    }
    /// Temporary allocations must be destroyed inside this unit-returning
    /// construction/validation boundary before their storage is released.
    /// # Safety
    /// Every allocation owner registered to the scope must have been
    /// destroyed before `build` returns, including on its error path. A
    /// captured Vec moved outside the closure would violate this contract.
    pub(in crate::execution) unsafe fn with_temporary_scope<'s>(
        &'s self,
        build: impl FnOnce(&mut CleanupScope<'s, 'a>) -> Result<(), ExecutionError>,
    ) -> Result<(), ExecutionError> {
        let mut cleanup = self.cleanup_scope();
        // Preserve the construction/validation failure before disposal can
        // encounter its own limit. Cleanup still runs after this sticky stop.
        let result = build(&mut cleanup).map_err(|error| self.fail(error));
        cleanup.destroyed();
        match result {
            Ok(()) => self.work(0),
            Err(error) => Err(self.fail(error)),
        }
    }

    /// Retain temporary allocations that must survive across a checked join.
    /// # Safety
    /// Every registered allocation must be destroyed inside `build` or owned
    /// by its return value. On error every registered owner must already be
    /// destroyed when `build` returns.
    #[cfg(test)]
    pub(in crate::execution::native) unsafe fn retain_temporary<'s, T>(
        &'s self,
        build: impl FnOnce(&mut CleanupScope<'s, 'a>) -> Result<T, ExecutionError>,
    ) -> Result<Temporary<'s, 'a, T>, ExecutionError> {
        let mut cleanup = self.cleanup_scope();
        match build(&mut cleanup) {
            Ok(value) => Ok(Temporary {
                value: Some(value),
                cleanup: Some(cleanup),
            }),
            Err(error) => {
                let error = self.fail(error);
                cleanup.destroyed();
                Err(error)
            }
        }
    }
    fn record(&self) -> &RefCell<Record> {
        self.binding.record
    }
    pub(in crate::execution) fn root(&self) -> FunctionId {
        self.binding.root
    }
    #[cfg(test)]
    pub(in crate::execution::native) fn fixture(&self) -> &'a Fixture {
        self.binding.fixture
    }
    /// A foreign executable is rejected before either account is touched.
    pub(in crate::execution) fn require_executable(
        &self,
        executable: &CheckedExecutable,
    ) -> Result<(), ExecutionError> {
        if !std::ptr::eq(self.binding.fixture.executable(), executable) {
            return Err(ExecutionError::integrity("N1 foreign executable"));
        }
        self.ready()
    }
    pub(in crate::execution) fn identity(&self) -> u64 {
        self.id
    }
    pub(in crate::execution::native) fn request_identity(&self) -> u64 {
        self.binding.request_id
    }
    /// Foreign association is rejected before touching either account.
    #[cfg(test)]
    fn require(&self, request: &Request, root: FunctionId) -> Result<(), ExecutionError> {
        if self.request_identity() != request.identity() || root != self.root() {
            return Err(ExecutionError::integrity("N1 foreign attempt"));
        }
        self.ready().map(|_| ())
    }
    fn ready(&self) -> Result<(), ExecutionError> {
        let record = self.record().borrow();
        if record.phase != Phase::Active || record.id != self.id {
            return Err(ExecutionError::integrity("N1 terminal attempt"));
        }
        if let Some(error) = record.first {
            return Err(error.error());
        }
        Ok(())
    }
    pub(in crate::execution) fn fail(&self, error: ExecutionError) -> ExecutionError {
        let mut record = self.record().borrow_mut();
        if record.phase != Phase::Active || record.id != self.id {
            return ExecutionError::integrity("N1 terminal attempt");
        }
        record.fail(error)
    }
    #[cfg_attr(test, track_caller)]
    pub(in crate::execution) fn work(&self, units: usize) -> Result<(), ExecutionError> {
        self.ready()?;
        let mut record = self.record().borrow_mut();
        record.work_left = match record.work_left.checked_sub(units) {
            Some(left) => left,
            None => {
                let error = record.fail(limit("N1 attempt work"));
                #[cfg(test)]
                {
                    crate::execution::native::trap_plan::denied(
                        record.storage_live,
                        record.storage_peak,
                        record.cleanup_spent,
                        record.work_left,
                        record.storage_left,
                        record.cleanup_reserved,
                    );
                    record.construction_denial = Some(ConstructionDenial {
                        resource: "work",
                        requested: units,
                        available: record.work_left,
                        live: record.storage_live,
                        peak: record.storage_peak,
                        reserved: record.cleanup_reserved,
                        site: std::panic::Location::caller(),
                    });
                }
                return Err(error);
            }
        };
        Ok(())
    }
    #[cfg(test)]
    pub(in crate::execution::native) fn start_compute_step_body(
        &self,
        occurrence: u8,
    ) -> Result<(), ExecutionError> {
        self.work(1)?;
        let mut record = self.record().borrow_mut();
        if record.compute_step_body_started.checked_add(1) != Some(occurrence) {
            return Err(record.fail(ExecutionError::integrity("N1 duplicate compute step body")));
        }
        record.compute_step_body_started = occurrence;
        Ok(())
    }
    #[cfg_attr(test, track_caller)]
    fn storage_preflight(&self, bytes: usize) -> Result<(), ExecutionError> {
        self.ready()?;
        let mut record = self.record().borrow_mut();
        if bytes > record.storage_left {
            let error = record.fail(limit("N1 attempt storage"));
            #[cfg(test)]
            {
                crate::execution::native::trap_plan::denied(
                    record.storage_live,
                    record.storage_peak,
                    record.cleanup_spent,
                    record.work_left,
                    record.storage_left,
                    record.cleanup_reserved,
                );
                record.construction_denial = Some(ConstructionDenial {
                    resource: "storage",
                    requested: bytes,
                    available: record.storage_left,
                    live: record.storage_live,
                    peak: record.storage_peak,
                    reserved: record.cleanup_reserved,
                    site: std::panic::Location::caller(),
                });
            }
            return Err(error);
        }
        Ok(())
    }
    fn charge_storage(&self, bytes: usize) -> Result<(), ExecutionError> {
        self.ready()?;
        let mut record = self.record().borrow_mut();
        let left = match record.storage_left.checked_sub(bytes) {
            Some(left) => left,
            None => return Err(record.fail(limit("N1 attempt storage"))),
        };
        let live = match record.storage_live.checked_add(bytes) {
            Some(live) => live,
            None => return Err(record.fail(limit("N1 live storage overflow"))),
        };
        record.storage_left = left;
        record.storage_live = live;
        Ok(())
    }
    fn allocation_succeeded(&self) {
        let mut record = self.record().borrow_mut();
        // The provisional reservation was made before allocator entry. Only
        // successful ownership contributes to actual live-storage peak.
        record.storage_peak = record.storage_peak.max(record.storage_live);
    }
    fn release_destroyed(&self, bytes: usize) -> Result<(), ExecutionError> {
        let mut record = self.record().borrow_mut();
        if record.phase != Phase::Active || record.id != self.id {
            return Err(ExecutionError::integrity("N1 foreign storage release"));
        }
        let live = record
            .storage_live
            .checked_sub(bytes)
            .ok_or_else(|| record.fail(ExecutionError::integrity("N1 double storage release")))?;
        let left = record
            .storage_left
            .checked_add(bytes)
            .ok_or_else(|| record.fail(limit("N1 storage release overflow")))?;
        record.storage_live = live;
        record.storage_left = left;
        Ok(())
    }
    // Allocation returned null: there was no object to destroy. Cancel only
    // its provisional live reservation; the allocation work stays paid.
    fn cancel_unallocated_reservation(&self, bytes: usize) -> Result<(), ExecutionError> {
        self.release_destroyed(bytes)
    }
    /// Exact, fallible first allocation for the private N1 construction path.
    /// Subsequent growth is rejected: standard `try_reserve_exact` is allowed
    /// to overallocate, and cannot enforce a strict peak-storage bound.
    #[cfg_attr(test, track_caller)]
    pub(in crate::execution) fn reserve_vec<T>(
        &self,
        vector: &mut Vec<T>,
        additional: usize,
        cleanup: &mut CleanupScope<'_, '_>,
    ) -> Result<(), ExecutionError> {
        cleanup.require_attempt(self)?;
        self.work(1)?;
        let target = vector
            .len()
            .checked_add(additional)
            .ok_or_else(|| self.fail(limit("N1 vector length overflow")))?;
        if additional == 0 && vector.is_empty() && vector.capacity() == 0 {
            return Ok(());
        }
        if !vector.is_empty() || vector.capacity() != 0 {
            return Err(self.fail(ExecutionError::integrity(
                "N1 vector must be fresh and empty",
            )));
        }
        if target != additional {
            return Err(self.fail(ExecutionError::integrity("N1 vector length mismatch")));
        }
        let layout = Layout::array::<T>(additional)
            .map_err(|_| self.fail(limit("N1 vector storage overflow")))?;
        if layout.size() == 0 {
            return Err(self.fail(ExecutionError::integrity("N1 zero-sized vector allocation")));
        }
        cleanup.preflight_bytes(self, layout.size())?;
        self.storage_preflight(layout.size())?;
        self.charge_storage(layout.size())?;
        // SAFETY: layout is the exact array layout for additional T values;
        // null is handled, length remains zero, and Vec owns this global
        // allocation with capacity exactly `additional` after construction.
        let pointer = unsafe { alloc(layout) as *mut T };
        if pointer.is_null() {
            self.cancel_unallocated_reservation(layout.size())?;
            return Err(self.fail(host("N1 vector allocation")));
        }
        // SAFETY: the pointer came from the global allocator with the same
        // Layout that Vec<T> uses for this exact capacity, is aligned and
        // non-null, and no elements are initialized yet.
        *vector = unsafe { Vec::from_raw_parts(pointer, 0, additional) };
        self.allocation_succeeded();
        cleanup.register_bytes(layout.size());
        Ok(())
    }
    /// Allocate one box through a fallible allocation. The value must itself
    /// have been built through accounted operations before entering here.
    #[cfg_attr(test, track_caller)]
    pub(in crate::execution::native) fn try_box<T>(
        &self,
        value: T,
        cleanup: &mut CleanupScope<'_, '_>,
    ) -> Result<Box<T>, ExecutionError> {
        cleanup.preflight_bytes(self, size_of::<T>())?;
        self.work(1)?;
        let layout = Layout::new::<T>();
        if layout.size() == 0 {
            return Ok(Box::new(value));
        }
        self.storage_preflight(layout.size())?;
        self.charge_storage(layout.size())?;
        // SAFETY: `alloc` returns memory aligned to `layout`, null is handled,
        // and the allocation is initialized exactly once before Box takes it.
        let pointer = unsafe { alloc(layout) as *mut T };
        if pointer.is_null() {
            self.cancel_unallocated_reservation(layout.size())?;
            return Err(self.fail(host("N1 box allocation")));
        }
        // SAFETY: pointer is non-null, suitably aligned and exclusively owned;
        // T is written once and Box assumes its allocation and destruction.
        unsafe {
            pointer.write(value);
            self.allocation_succeeded();
            cleanup.register_bytes(layout.size());
            Ok(Box::from_raw(pointer))
        }
    }
    /// Prepay a bounded cleanup step while work is still available; cleanup
    /// may consume this escrow after a sticky failure but cannot resume work.
    fn reserve_cleanup(&self, units: usize) -> Result<(), ExecutionError> {
        self.work(units)?;
        let mut record = self.record().borrow_mut();
        record.cleanup_reserved = record
            .cleanup_reserved
            .checked_add(units)
            .ok_or_else(|| record.fail(limit("N1 cleanup overflow")))?;
        Ok(())
    }
    fn cleanup(&self, units: usize, allocations: usize) -> Result<(), ExecutionError> {
        let mut record = self.record().borrow_mut();
        if record.phase != Phase::Active || record.id != self.id {
            return Err(ExecutionError::integrity("N1 terminal cleanup attempt"));
        }
        record.cleanup_reserved = record
            .cleanup_reserved
            .checked_sub(units)
            .ok_or_else(|| record.fail(limit("N1 cleanup exhausted")))?;
        // The work escrow includes attempted operations and nodes. Only
        // successful heap allocations count toward actual disposal allowance.
        record.cleanup_spent = record
            .cleanup_spent
            .checked_add(allocations)
            .ok_or_else(|| record.fail(limit("N1 cleanup count overflow")))?;
        record.cleanup_left = match record.cleanup_left.checked_sub(allocations) {
            Some(left) => left,
            None => {
                record.cleanup_left = 0;
                return Err(record.fail(limit("N1 cleanup allowance")));
            }
        };
        Ok(())
    }

    /// Verify the three remaining destruction ledgers while failure is still
    /// allowed. This debit bounds the fixed checks and three ledger visits.
    #[cfg(test)]
    pub(in crate::execution::native) fn preflight_trap_retirement(
        &self,
        scopes: [&CleanupScope<'_, '_>; 3],
    ) -> Result<(), ExecutionError> {
        self.work(96)?;
        let fail = || self.fail(ExecutionError::integrity("N1 trap retirement ledger"));
        if self.root() != FunctionId(3)
            || std::ptr::eq(scopes[0], scopes[1])
            || std::ptr::eq(scopes[0], scopes[2])
            || std::ptr::eq(scopes[1], scopes[2])
        {
            return Err(fail());
        }
        let mut bytes = 0_usize;
        let mut allocations = 0_usize;
        // The attempt itself retains one prepaid terminal transition.
        let mut reserved = 1_usize;
        for scope in scopes {
            if !std::ptr::eq(self, scope.attempt)
                || scope.destroyed
                || scope.allocations > scope.reserved
            {
                return Err(fail());
            }
            bytes = bytes.checked_add(scope.bytes).ok_or_else(fail)?;
            allocations = allocations
                .checked_add(scope.allocations)
                .ok_or_else(fail)?;
            reserved = reserved.checked_add(scope.reserved).ok_or_else(fail)?;
        }
        let paid = {
            let record = self.record().borrow();
            record.generation == self.generation
                && record.work_left <= record.work_initial
                && record.storage_live == bytes
                && record.storage_left.checked_add(bytes) == Some(self.storage_initial)
                && record.cleanup_reserved == reserved
                && allocations <= record.cleanup_left
                && record.cleanup_spent.checked_add(allocations).is_some()
        };
        if !paid {
            return Err(fail());
        }
        // Any prefix of the three releases stays within these checked totals.
        // The last release restores the initial storage and leaves only close's
        // own reservation. The caller must finish destruction without new work.
        Ok(())
    }

    /// A successfully accounted local slice reaches only a closed boundary.
    /// This operation creates no plan, replay, product, or invocation token.
    pub(in crate::execution) fn finish_closed(self) -> Result<(), ExecutionError> {
        self.ready()?;
        let mut record = self.record().borrow_mut();
        if record.cleanup_reserved != 1 {
            return Err(record.fail(ExecutionError::integrity("N1 unreconciled cleanup")));
        }
        if record.storage_live != 0 {
            return Err(record.fail(ExecutionError::integrity("N1 live storage at closure")));
        }
        record.close();
        Ok(())
    }
    #[cfg(test)]
    pub(in crate::execution) fn remaining(&self) -> (usize, usize, usize) {
        let record = self.record().borrow();
        (
            record.work_left,
            record.storage_left,
            record.cleanup_reserved,
        )
    }

    #[cfg(test)]
    pub(in crate::execution::native) fn work_spent(&self) -> Option<usize> {
        let record = self.record().borrow();
        checked_work_spent(record.work_initial, record.work_left)
    }

    #[cfg(test)]
    pub(in crate::execution::native) fn construction_denial(&self) -> Option<ConstructionDenial> {
        self.record().borrow().construction_denial
    }

    /// Record one scope's actual drop position and accounting. Infallible and
    /// allocation-free: it charges no work and creates no owner.
    #[cfg(test)]
    fn note_cleanup(&self, event: CleanupEvent) {
        let mut record = self.record().borrow_mut();
        let index = record.cleanup_events_len;
        if index < record.cleanup_events.len() {
            record.cleanup_events[index] = Some(event);
            record.cleanup_events_len = index + 1;
        }
    }
}
impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        let mut record = self.record().borrow_mut();
        if record.id != self.id {
            return;
        }
        if record.phase == Phase::Active {
            record.fail(ExecutionError::integrity("N1 attempt abandoned"));
            record.close();
        }
        if record.phase == Phase::Closed {
            // The terminal transition was prepaid; escrow is consumed, not
            // returned to the next attempt's work account.
            record.cleanup_reserved = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(root: FunctionId) -> Request {
        Request::new(Fixture::prepare(Fixture::frozen_bytes()).unwrap(), root).unwrap()
    }

    #[test]
    fn trap_t2_retained_prefix_accepts_exact_limit() {
        let limit = 669_633;
        let spent = checked_work_spent(727_185, 57_552);
        assert_eq!(spent, Some(669_633));
        assert!(matches!(spent, Some(value) if value <= limit));
    }

    #[test]
    fn trap_t2_retained_prefix_rejects_limit_plus_one() {
        let limit = 669_633;
        let spent = checked_work_spent(727_185, 57_551);
        assert_eq!(spent, Some(669_634));
        assert!(!matches!(spent, Some(value) if value <= limit));
    }

    #[test]
    fn trap_t2_retained_prefix_rejects_remaining_above_initial() {
        let limit = 669_633;
        let spent = checked_work_spent(727_185, 727_186);
        assert_eq!(spent, None);
        assert!(!matches!(spent, Some(value) if value <= limit));
    }

    #[test]
    fn original_root_reissues_only_a_distinct_identity_after_abandonment() {
        let root = FunctionId(2);
        let retained = request(root);
        let request_id = retained.identity();
        let owner = retained.begin_attempt(4, 16).unwrap();
        let original_id = owner.identity();
        assert_ne!(request_id, 0);
        assert_ne!(request_id, original_id);
        assert_ne!(original_id, 0);
        assert_eq!(owner.request_identity(), request_id);
        assert!(retained.begin_attempt(4, 16).is_err());
        owner.work(1).unwrap();
        assert_eq!(owner.remaining(), (2, 16, 1));
        drop(owner);
        let later = retained.begin_attempt(4, 16).unwrap();
        assert_eq!(later.request_identity(), request_id);
        assert_ne!(later.identity(), original_id);
        assert_eq!(retained.attempt.borrow().terminal_through, 1);
        assert_eq!(
            retained.attempt.borrow().last_terminal.unwrap().id,
            original_id
        );
        later.finish_closed().unwrap();
        let different_root = request(FunctionId(3));
        let other = different_root.begin_attempt(4, 16).unwrap();
        assert_ne!(other.request_identity(), request_id);
        assert_ne!(other.identity(), original_id);
        other.finish_closed().unwrap();
        assert!(different_root.begin_attempt(4, 16).is_ok());
    }

    #[test]
    fn first_failure_survives_drop_and_other_failure() {
        let root = FunctionId(2);
        let retained = request(root);
        let owner = retained.begin_attempt(2, 8).unwrap();
        let first = owner.work(2).unwrap_err();
        assert_eq!(owner.fail(ExecutionError::integrity("later")), first);
        assert_eq!(owner.work(0).unwrap_err(), first);
        drop(owner);
        let record = retained.attempt.borrow();
        assert_eq!(
            record.last_terminal.unwrap().failure.unwrap().error(),
            first
        );
        drop(record);
        let fresh = retained.begin_attempt(8, 8).unwrap();
        assert!(fresh.work(0).is_ok());
    }

    #[test]
    fn foreign_approval_and_root_leave_both_accounts_untouched() {
        let root = FunctionId(2);
        let retained = request(root);
        let foreign = request(root);
        let owner = retained.begin_attempt(20, 80).unwrap();
        let other = foreign.begin_attempt(20, 80).unwrap();
        let cleanup = owner.cleanup_scope();
        let own = owner.remaining();
        let theirs = other.remaining();
        assert_ne!(retained.identity(), foreign.identity());
        assert!(owner
            .require_executable(foreign.fixture().executable())
            .is_err());
        assert!(owner.require(&foreign, root).is_err());
        assert!(owner.require(&retained, FunctionId(3)).is_err());
        assert!(cleanup.require_attempt(&other).is_err());
        assert_eq!(owner.remaining(), own);
        assert_eq!(other.remaining(), theirs);
        drop(cleanup);
        owner
            .require_executable(retained.fixture().executable())
            .unwrap();
        owner.require(&retained, root).unwrap();
        other.require(&foreign, root).unwrap();
    }

    #[test]
    fn crossed_cleanup_account_fails_before_allocation() {
        let root = FunctionId(4);
        let retained = request(root);
        let foreign = request(root);
        let owner = retained.begin_attempt(20_000_000, 20_000_000).unwrap();
        let other = foreign.begin_attempt(20_000_000, 20_000_000).unwrap();
        let mut wrong = other.cleanup_scope();
        let first = owner.remaining();
        let second = other.remaining();
        let mut vector = Vec::<u64>::new();
        assert!(owner.reserve_vec(&mut vector, 1, &mut wrong).is_err());
        assert_eq!(owner.remaining(), first);
        assert_eq!(other.remaining(), second);
        owner.work(0).unwrap();
        other.work(0).unwrap();
    }

    #[test]
    fn real_capacity_and_box_are_charged_before_closed_boundary() {
        let retained = request(FunctionId(4));
        let owner = retained.begin_attempt(20, 80).unwrap();
        let mut values = Vec::<u64>::new();
        let mut scope = owner.cleanup_scope();
        scope.reserve_allocation(2).unwrap();
        owner.reserve_vec(&mut values, 3, &mut scope).unwrap();
        values.extend([1, 2, 3]);
        let boxed = owner.try_box(42_u64, &mut scope).unwrap();
        assert_eq!(*boxed, 42);
        assert_eq!(
            owner.remaining().1,
            80 - values.capacity() * size_of::<u64>() - size_of::<u64>()
        );
        drop(boxed);
        drop(values);
        scope.destroyed();
        owner.finish_closed().unwrap();
        assert!(retained.begin_attempt(20, 80).is_ok());
    }

    #[test]
    fn storage_limit_overflow_and_cleanup_exhaustion_are_sticky() {
        let retained = request(FunctionId(6));
        let owner = retained.begin_attempt(5, 7).unwrap();
        let mut scope = owner.cleanup_scope();
        let mut values = Vec::<u64>::new();
        let failure = owner.reserve_vec(&mut values, 1, &mut scope).unwrap_err();
        assert_eq!(values.capacity(), 0);
        assert_eq!(owner.work(0).unwrap_err(), failure);
        assert!(owner.cleanup(2, 0).is_err());
        assert_eq!(owner.work(0).unwrap_err(), failure);
        scope.destroyed();
        drop(owner);
        assert!(retained.begin_attempt(100, 100).is_ok());

        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(5, usize::MAX).unwrap();
        let mut scope = owner.cleanup_scope();
        let mut values = Vec::<u64>::new();
        let failure = owner
            .reserve_vec(&mut values, usize::MAX, &mut scope)
            .unwrap_err();
        assert_eq!(values.capacity(), 0);
        assert_eq!(owner.work(0).unwrap_err(), failure);
        scope.destroyed();
    }

    #[test]
    fn exhausted_cleanup_before_failure_is_recorded() {
        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(5, 8).unwrap();
        owner.cleanup(1, 0).unwrap();
        let first = owner.cleanup(1, 0).unwrap_err();
        assert_eq!(owner.work(0).unwrap_err(), first);
        drop(owner);
        assert!(retained.begin_attempt(50, 50).is_ok());
    }

    #[test]
    fn prepaid_cleanup_runs_after_storage_drop_without_restarting_work() {
        let retained = request(FunctionId(2));
        let owner = retained.begin_attempt(5, 64).unwrap();
        let mut cleanup = owner.cleanup_scope();
        cleanup.reserve_allocation(1).unwrap();
        let mut values = Vec::<u64>::new();
        owner.reserve_vec(&mut values, 2, &mut cleanup).unwrap();
        values.extend([4, 5]);
        let first = owner.work(100).unwrap_err();
        drop(values);
        cleanup.destroyed();
        assert_eq!(owner.remaining().2, 1); // terminal transition only
        assert_eq!(owner.work(0).unwrap_err(), first);
    }

    #[test]
    fn real_source_reaches_closed_boundary_with_exact_lawful_budget() {
        const HIGH: usize = 20_000_000;
        let root = FunctionId(4);
        let baseline = request(root);
        run_accounted_slice(&baseline, HIGH, HIGH).unwrap();
        let record = baseline.attempt.borrow();
        assert_eq!(record.phase, Phase::Closed);
        assert!(record.first.is_none());
        let required_work = HIGH - record.work_left;
        let required_storage = record.storage_peak;
        assert_eq!(record.storage_live, 0);
        assert_eq!(record.storage_left, HIGH);
        assert!(required_work > 1 && required_storage > 0);
        drop(record);

        let exact = request(root);
        run_accounted_slice(&exact, required_work, required_storage).unwrap();
        assert!(exact.begin_attempt(HIGH, HIGH).is_ok());

        let short = request(root);
        let first = run_accounted_slice(&short, required_work - 1, required_storage).unwrap_err();
        assert!(matches!(first.kind, ErrorKind::ConfiguredLimit(_)));
        let record = short.attempt.borrow();
        assert_eq!(record.phase, Phase::Closed);
        assert!(record.first.is_some());
        drop(record);
        assert!(short.begin_attempt(HIGH, HIGH).is_ok());
    }

    #[test]
    fn real_source_storage_failure_is_terminal_and_separate_approval_survives() {
        let root = FunctionId(4);
        let failed = request(root);
        let first = run_accounted_slice(&failed, 20_000_000, 1).unwrap_err();
        assert!(matches!(first.kind, ErrorKind::ConfiguredLimit(_)));
        assert!(failed.begin_attempt(20_000_000, 20_000_000).is_ok());
        let independent = request(root);
        run_accounted_slice(&independent, 20_000_000, 20_000_000).unwrap();
    }

    #[test]
    fn real_entry_exhausts_before_admission_and_can_only_reissue_fresh() {
        let root = FunctionId(4);
        let limited = request(root);
        // One unit pays only for the terminal transition; admission's first
        // source-bound charge cannot start and no Contract is constructed.
        let first = run_accounted_slice(&limited, 1, 20_000_000).unwrap_err();
        assert_eq!(first.kind, ErrorKind::ConfiguredLimit("N1 attempt work"));
        assert_eq!(limited.attempt_snapshot(), (0, 20_000_000, true, true));
        assert!(limited.begin_attempt(20_000_000, 20_000_000).is_ok());
        let lawful = request(root);
        run_accounted_slice(&lawful, 20_000_000, 20_000_000).unwrap();
    }

    #[test]
    fn two_real_attempts_retain_the_same_request_and_first_terminal_summary() {
        const LIMIT: usize = 20_000_000;
        let root = FunctionId(2);
        let retained = request(root);
        let request_id = retained.identity();
        let executable = retained.fixture().executable();
        run_accounted_slice(&retained, LIMIT, LIMIT).unwrap();
        let first = retained.attempt.borrow();
        let first_summary = first.last_terminal.unwrap();
        assert_eq!((first.generation, first.terminal_through), (1, 1));
        assert!(first_summary.work_spent > 1 && first_summary.storage_peak > 0);
        assert_eq!(first.storage_live, 0);
        drop(first);

        run_accounted_slice(&retained, LIMIT, LIMIT).unwrap();
        assert_eq!(retained.identity(), request_id);
        assert!(std::ptr::eq(retained.fixture().executable(), executable));
        let second = retained.attempt.borrow();
        let preserved = second.first_terminal.unwrap();
        let latest = second.last_terminal.unwrap();
        assert_ne!(second.id, first_summary.id);
        assert_eq!((second.generation, second.terminal_through), (2, 2));
        assert_eq!(preserved.id, first_summary.id);
        assert_eq!(preserved.work_spent, first_summary.work_spent);
        assert_eq!(preserved.cleanup_spent, first_summary.cleanup_spent);
        assert_eq!(preserved.storage_peak, first_summary.storage_peak);
        assert!(preserved.failure.is_none());
        assert_eq!(latest.id, second.id);
        assert_eq!(latest.work_spent, first_summary.work_spent);
        assert_eq!(latest.storage_peak, first_summary.storage_peak);
        assert_eq!((second.storage_live, second.storage_left), (0, LIMIT));
        assert!(second.first.is_none());
    }

    #[test]
    fn stale_reconstructed_owner_cannot_affect_a_new_same_root_attempt() {
        let root = FunctionId(4);
        let retained = request(root);
        let first = retained.begin_attempt(2, 100).unwrap();
        let old_id = first.identity();
        let old_generation = first.generation;
        let failure = first.work(2).unwrap_err();
        drop(first);
        let new = retained.begin_attempt(20, 100).unwrap();
        let before = new.remaining();
        assert_eq!(retained.attempt.borrow().last_terminal.unwrap().id, old_id);
        assert_eq!(
            retained
                .attempt
                .borrow()
                .last_terminal
                .unwrap()
                .failure
                .unwrap()
                .error(),
            failure
        );
        // Only this private component test can construct a stale handle.
        // Production-shaped code has no constructor or caller-supplied ID.
        let stale = Attempt {
            binding: RequestBinding {
                fixture: retained.fixture(),
                record: &retained.attempt,
                root,
                request_id: retained.identity(),
            },
            id: old_id,
            generation: old_generation,
            storage_initial: 100,
        };
        assert_eq!(
            stale.work(0).unwrap_err().kind,
            ErrorKind::Integrity("N1 terminal attempt")
        );
        assert_eq!(
            stale.fail(ExecutionError::integrity("crossed")).kind,
            ErrorKind::Integrity("N1 terminal attempt")
        );
        assert!(stale.cleanup(1, 0).is_err());
        assert!(stale.release_destroyed(0).is_err());
        drop(stale);
        assert_eq!(new.remaining(), before);
        new.work(1).unwrap();
        new.finish_closed().unwrap();
        let record = retained.attempt.borrow();
        let original = record.first_terminal.unwrap();
        assert_eq!(original.id, old_id);
        assert_eq!(original.failure.unwrap().error(), failure);
        assert!(record.last_terminal.unwrap().failure.is_none());
        drop(record);
        let independent = request(root);
        let distinct = independent.begin_attempt(20, 100).unwrap();
        assert_ne!(distinct.identity(), old_id);
        assert_ne!(distinct.identity(), retained.attempt.borrow().id);
    }

    #[test]
    fn retained_contract_and_temporary_plan_storage_release_after_destruction() {
        let root = FunctionId(4);
        let retained = request(root);
        let owner = retained.begin_attempt(20_000_000, 20_000_000).unwrap();
        let admitted = super::super::super::admit::admit_accounted(&owner).unwrap();
        let (live, peak, _, _) = retained.attempt_storage_snapshot();
        assert!(live > 0 && peak >= live);
        super::super::super::plan::lower_accounted(&admitted).unwrap();
        let (still_live, later_peak, _, _) = retained.attempt_storage_snapshot();
        assert_eq!(still_live, live, "the retained Contract is still owned");
        assert!(later_peak >= peak);
        drop(admitted);
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
        owner.finish_closed().unwrap();
        assert_eq!(retained.attempt_storage_snapshot().2, 20_000_000);
    }

    #[test]
    fn premature_scope_drop_never_releases_a_live_allocation_or_reissues() {
        let root = FunctionId(4);
        let retained = request(root);
        let owner = retained.begin_attempt(20, 80).unwrap();
        let mut scope = owner.cleanup_scope();
        scope.reserve_allocation(1).unwrap();
        let mut live = Vec::<u64>::new();
        owner.reserve_vec(&mut live, 1, &mut scope).unwrap();
        assert_eq!(retained.attempt_storage_snapshot().0, 8);
        drop(scope); // no destruction proof; terminal, with capacity still live
        assert_eq!(live.capacity(), 1);
        assert_eq!(retained.attempt_storage_snapshot().0, 8);
        assert!(owner.work(0).is_err());
        drop(live);
        drop(owner);
        assert!(retained.begin_attempt(20, 80).is_err());
    }

    #[test]
    fn real_source_cleanup_exact_and_one_short_are_terminally_distinct() {
        const LIMIT: usize = 20_000_000;
        let root = FunctionId(2);
        let baseline = request(root);
        run_accounted_slice_with_cleanup(&baseline, LIMIT, LIMIT, LIMIT).unwrap();
        let cleanup = baseline.attempt_storage_snapshot().3;
        assert!(cleanup > 1);
        let exact = request(root);
        run_accounted_slice_with_cleanup(&exact, LIMIT, LIMIT, cleanup).unwrap();
        assert_eq!(exact.attempt_storage_snapshot().0, 0);
        let short = request(root);
        let failure =
            run_accounted_slice_with_cleanup(&short, LIMIT, LIMIT, cleanup - 1).unwrap_err();
        assert_eq!(
            failure.kind,
            ErrorKind::ConfiguredLimit("N1 cleanup allowance")
        );
        assert_eq!(short.attempt_storage_snapshot().0, 0);
        let record = short.attempt.borrow();
        assert_eq!(
            record.last_terminal.unwrap().failure.unwrap().error(),
            failure
        );
        let rejected_id = record.id;
        drop(record);
        run_accounted_slice_with_cleanup(&short, LIMIT, LIMIT, cleanup).unwrap();
        let record = short.attempt.borrow();
        assert_ne!(record.id, rejected_id);
        let original = record.first_terminal.unwrap();
        assert_eq!(original.id, rejected_id);
        assert_eq!(original.failure.unwrap().error(), failure);
        assert!(record.last_terminal.unwrap().failure.is_none());
    }

    #[test]
    fn first_storage_failure_survives_cleanup_exhaustion_after_real_allocations() {
        const LIMIT: usize = 20_000_000;
        let root = FunctionId(2);
        let baseline = request(root);
        let owner = baseline.begin_attempt(LIMIT, LIMIT).unwrap();
        let admitted = super::super::super::admit::admit_accounted(&owner).unwrap();
        // At zero cleanup allowance the admission scope must reach its
        // storage failure before any successful temporary scope can dispose.
        // A later plan allocation can raise the full attempt's peak.
        let short_storage = baseline.attempt_storage_snapshot().1 - 1;
        drop(admitted);
        owner.finish_closed().unwrap();
        let failed = request(root);
        let first = run_accounted_slice_with_cleanup(&failed, LIMIT, short_storage, 0).unwrap_err();
        assert_eq!(first.kind, ErrorKind::ConfiguredLimit("N1 attempt storage"));
        let record = failed.attempt.borrow();
        assert!(
            record.cleanup_spent > 0,
            "actual allocations reached disposal"
        );
        assert_eq!(record.storage_live, 0);
        assert_eq!(
            record.last_terminal.unwrap().failure.unwrap().error(),
            first
        );
    }

    #[test]
    fn capacity_edge_and_double_release_fail_without_reusable_authority() {
        let root = FunctionId(4);
        let retained = request(root);
        let owner = retained.begin_attempt(20, 80).unwrap();
        let mut scope = owner.cleanup_scope();
        scope.reserve_allocation(1).unwrap();
        let mut values = Vec::<u64>::new();
        owner.reserve_vec(&mut values, 1, &mut scope).unwrap();
        drop(values);
        scope.destroyed();
        assert_eq!(retained.attempt_storage_snapshot().0, 0);
        let failure = owner.release_destroyed(8).unwrap_err();
        assert_eq!(
            failure.kind,
            ErrorKind::Integrity("N1 double storage release")
        );
        assert_eq!(owner.work(0).unwrap_err(), failure);
        drop(owner);

        let separate = request(root);
        let owner = separate.begin_attempt(20, usize::MAX).unwrap();
        let mut scope = owner.cleanup_scope();
        let mut preallocated = Vec::<u64>::with_capacity(1);
        let first = owner
            .reserve_vec(&mut preallocated, 1, &mut scope)
            .unwrap_err();
        assert_eq!(
            first.kind,
            ErrorKind::Integrity("N1 vector must be fresh and empty")
        );
        assert_eq!(owner.work(0).unwrap_err(), first);
        scope.destroyed();
    }

    #[test]
    fn issuer_generation_overflow_does_not_wrap_or_mutate_another_request() {
        let root = FunctionId(4);
        let retained = request(root);
        {
            let mut record = retained.attempt.borrow_mut();
            record.generation = u64::MAX;
            record.terminal_through = u64::MAX;
            record.phase = Phase::Closed;
        }
        assert_eq!(
            retained.begin_attempt(10, 10).err().unwrap().kind,
            ErrorKind::Integrity("N1 issuer generation overflow")
        );
        let separate = request(FunctionId(2));
        let other = separate.begin_attempt(10, 10).unwrap();
        other.work(1).unwrap();
        other.finish_closed().unwrap();
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2A ABA identity-reuse component probe"]
    fn aba_001_component_probe() {
        let profile = crate::execution::native::trap_plan_static::PROFILE;
        let root = FunctionId(3);
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).expect("authentic frozen fixture");
        let issuer = TrapRequest::new(&fixture, profile).expect("trap issuer");
        let live = issuer.begin_attempt(2, 64).expect("live one-shot attempt");
        assert_eq!((live.generation, live.root()), (1, root));
        let before = issuer.entry_observation();

        // Subprobe A: exact real borrows and reused live numeric attempt_id,
        // paired with stale (0) and future (2) generation numbers.
        for bad_generation in [0_u64, 2_u64] {
            let aba_generation = Attempt {
                binding: RequestBinding {
                    fixture: &fixture,
                    record: &issuer.attempt,
                    root,
                    request_id: issuer.id,
                },
                id: live.identity(),
                generation: bad_generation,
                storage_initial: 64,
            };
            assert!(std::ptr::eq(aba_generation.record(), live.record()));
            assert!(std::ptr::eq(aba_generation.fixture(), live.fixture()));
            assert_eq!(aba_generation.request_identity(), live.request_identity());
            assert_eq!(aba_generation.identity(), live.identity());
            assert_eq!(aba_generation.root(), root);
            let err = issuer
                .require_attempt(&aba_generation)
                .expect_err("wrong generation must reject");
            assert_eq!(err, ExecutionError::integrity("N1 foreign trap attempt"));
            // `live` remains the sole Drop owner for `live.identity()`.
            std::mem::forget(aba_generation);
            assert_eq!(issuer.entry_observation(), before);
        }

        // Subprobe B: exact real borrows and matching live generation (1),
        // paired with a stale numeric attempt_id.
        let stale_id = Attempt {
            binding: RequestBinding {
                fixture: &fixture,
                record: &issuer.attempt,
                root,
                request_id: issuer.id,
            },
            id: live.identity() - 1,
            generation: live.generation,
            storage_initial: 64,
        };
        assert_eq!(
            issuer.require_attempt(&stale_id),
            Err(ExecutionError::integrity("N1 terminal attempt"))
        );
        assert_eq!(
            stale_id.work(0),
            Err(ExecutionError::integrity("N1 terminal attempt"))
        );
        assert_eq!(
            stale_id.fail(ExecutionError::integrity("aba-crossed")),
            ExecutionError::integrity("N1 terminal attempt")
        );
        assert_eq!(
            stale_id.cleanup(1, 0),
            Err(ExecutionError::integrity("N1 terminal cleanup attempt"))
        );
        assert_eq!(
            stale_id.release_destroyed(0),
            Err(ExecutionError::integrity("N1 foreign storage release"))
        );
        drop(stale_id);
        assert_eq!(issuer.entry_observation(), before);
        live.work(1).expect("live attempt remains healthy");
        assert_eq!(live.finish_closed(), Ok(()));
        let closed = issuer.entry_observation();
        assert_eq!(closed.phase, "closed");
        assert!(closed.first.is_none());
        assert_eq!(
            issuer.begin_attempt(2, 64).err(),
            Some(ExecutionError::integrity("N1 trap request already issued"))
        );

        // Subprobe C: retirement preflight generation check on its own dedicated
        // one-shot trap account (1 escrow + 96 retirement preflight = 97 work).
        let retire_issuer = TrapRequest::new(&fixture, profile).expect("retirement trap issuer");
        let retire_live = retire_issuer
            .begin_attempt(97, 0)
            .expect("exact retirement probe account");
        let s0 = retire_live.cleanup_scope();
        let s1 = retire_live.cleanup_scope();
        let s2 = retire_live.cleanup_scope();
        let aba_retire = Attempt {
            binding: RequestBinding {
                fixture: &fixture,
                record: &retire_issuer.attempt,
                root,
                request_id: retire_issuer.id,
            },
            id: retire_live.identity(),
            generation: 0,
            storage_initial: 0,
        };
        let retire_err = aba_retire
            .preflight_trap_retirement([&s0, &s1, &s2])
            .expect_err("retirement preflight must reject mismatched generation");
        assert_eq!(
            retire_err,
            ExecutionError::integrity("N1 trap retirement ledger")
        );
        std::mem::forget(aba_retire);
        s2.destroyed();
        s1.destroyed();
        s0.destroyed();
        assert_eq!(retire_live.remaining(), (0, 0, 1));
        assert_eq!(retire_live.finish_closed(), Err(retire_err.clone()));
        let retire_closed = retire_issuer.entry_observation();
        assert_eq!(retire_closed.phase, "closed");
        assert_eq!(retire_closed.first, Some(retire_err));
        assert_eq!(
            retire_closed.last_terminal.as_ref().map(|t| t.work_spent),
            Some(97)
        );

        // Subprobe D: multi-generation Request(FunctionId(3)) reusing the exact
        // same &RefCell<Record> address across generation 1 -> generation 2.
        let multi = request(root);
        let gen1 = multi.begin_attempt(2, 64).expect("generation 1");
        let (id1, g1) = (gen1.identity(), gen1.generation);
        assert_eq!(g1, 1);
        gen1.work(1).unwrap();
        gen1.finish_closed().unwrap();
        let gen2 = multi.begin_attempt(2, 64).expect("generation 2");
        let (id2, g2) = (gen2.identity(), gen2.generation);
        assert_eq!(g2, 2);
        assert!(id2 > id1);
        let gen2_before = gen2.remaining();
        for candidate_gen in [g1, g2] {
            let stale = Attempt {
                binding: RequestBinding {
                    fixture: multi.fixture(),
                    record: &multi.attempt,
                    root,
                    request_id: multi.identity(),
                },
                id: id1,
                generation: candidate_gen,
                storage_initial: 64,
            };
            assert_eq!(
                stale.work(0),
                Err(ExecutionError::integrity("N1 terminal attempt"))
            );
            assert_eq!(
                stale.fail(ExecutionError::integrity("aba-gen2")),
                ExecutionError::integrity("N1 terminal attempt")
            );
            drop(stale);
            assert_eq!(gen2.remaining(), gen2_before);
        }
        gen2.work(1).unwrap();
        assert_eq!(gen2.finish_closed(), Ok(()));
        eprintln!(
            "ABA-001 trap_id={} retire_id={} multi_ids=({id1},{id2}) generations=({g1},{g2}) status=PASS",
            closed.attempt_id, retire_closed.attempt_id
        );
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B ACCOUNTING-001 component arithmetic and escrow probe"]
    fn accounting_001_component_boundaries() {
        let profile = crate::execution::native::trap_plan_static::PROFILE;
        let root = FunctionId(3);
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).expect("authentic frozen fixture");

        // Subprobe A: zero-work issuance (terminal escrow unavailable) and 1-unit escrow-only issuance.
        let zero_issuer = TrapRequest::new(&fixture, profile).expect("zero-work trap issuer");
        let zero_err = zero_issuer
            .begin_attempt(0, 64)
            .err()
            .expect("work=0 must fail terminal escrow");
        assert_eq!(
            zero_err.kind,
            ErrorKind::ConfiguredLimit("N1 attempt cleanup")
        );
        let zero_obs = zero_issuer.entry_observation();
        assert_eq!(zero_obs.phase, "closed");
        assert_eq!(zero_obs.generation, 1);
        assert_eq!(zero_obs.terminal_through, 1);
        assert_eq!(zero_obs.cleanup_reserved, 0);
        assert_eq!(zero_obs.first.as_ref(), Some(&zero_err));
        assert_eq!(
            zero_obs.last_terminal.as_ref().map(|t| t.work_spent),
            Some(0)
        );
        assert_eq!(
            zero_issuer.begin_attempt(2, 64).err(),
            Some(ExecutionError::integrity("N1 trap request already issued"))
        );

        let one_clean_issuer = TrapRequest::new(&fixture, profile).expect("1-unit clean issuer");
        let one_clean = one_clean_issuer
            .begin_attempt(1, 0)
            .expect("1-unit escrow account");
        assert_eq!(one_clean.remaining(), (0, 0, 1));
        assert_eq!(one_clean.work(0), Ok(()));
        assert_eq!(one_clean.finish_closed(), Ok(()));
        let one_clean_obs = one_clean_issuer.entry_observation();
        assert_eq!(one_clean_obs.phase, "closed");
        assert_eq!(one_clean_obs.cleanup_reserved, 0);
        assert_eq!(
            one_clean_obs.last_terminal.as_ref().map(|t| t.work_spent),
            Some(1)
        );

        let one_short_issuer = TrapRequest::new(&fixture, profile).expect("1-unit short issuer");
        let one_short = one_short_issuer
            .begin_attempt(1, 0)
            .expect("1-unit short account");
        let one_short_err = one_short
            .work(1)
            .expect_err("0 available after terminal escrow");
        assert_eq!(
            one_short_err.kind,
            ErrorKind::ConfiguredLimit("N1 attempt work")
        );
        let denial = one_short.construction_denial().expect("work denial record");
        assert_eq!((denial.requested, denial.available), (1, 0));
        assert_eq!(one_short.finish_closed(), Err(one_short_err));

        // Subprobe B: checked work underflow and cleanup-reservation overflow boundaries.
        let overflow_req = request(root);
        let overflow_owner = overflow_req
            .begin_attempt(10, 0)
            .expect("work-overflow account");
        let max_work_err = overflow_owner
            .work(usize::MAX)
            .expect_err("usize::MAX work must reject");
        assert_eq!(
            max_work_err.kind,
            ErrorKind::ConfiguredLimit("N1 attempt work")
        );
        assert_eq!(overflow_owner.remaining(), (9, 0, 1));
        assert_eq!(overflow_owner.work(0), Err(max_work_err.clone()));
        assert_eq!(overflow_owner.finish_closed(), Err(max_work_err));

        let scope_ovf_req = request(root);
        let scope_ovf_owner = scope_ovf_req
            .begin_attempt(10, 0)
            .expect("scope-count account");
        let mut scope_ovf = scope_ovf_owner.cleanup_scope();
        scope_ovf.reserve_allocation(1).expect("reserve 1");
        let count_ovf_err = scope_ovf
            .reserve_allocation(usize::MAX)
            .expect_err("scope.reserved + usize::MAX must overflow");
        assert_eq!(
            count_ovf_err.kind,
            ErrorKind::ConfiguredLimit("N1 cleanup count overflow")
        );
        // Failed scope checked_add happens before reserve_cleanup debits work.
        assert_eq!(scope_ovf_owner.remaining(), (8, 0, 2));
        scope_ovf.destroyed();
        assert_eq!(scope_ovf_owner.finish_closed(), Err(count_ovf_err));

        let rec_escrow_req = request(root);
        let rec_escrow_owner = rec_escrow_req
            .begin_attempt(4, 0)
            .expect("escrow-ovf account");
        rec_escrow_req.attempt.borrow_mut().cleanup_reserved = usize::MAX;
        let escrow_ovf_err = rec_escrow_owner
            .reserve_cleanup(1)
            .expect_err("record.cleanup_reserved + 1 must overflow");
        assert_eq!(
            escrow_ovf_err.kind,
            ErrorKind::ConfiguredLimit("N1 cleanup overflow")
        );
        drop(rec_escrow_owner);

        // Subprobe C: storage, vector length/layout, ZST, live-storage, and release arithmetic.
        let layout_req = request(root);
        let layout_owner = layout_req
            .begin_attempt(20, usize::MAX)
            .expect("layout account");
        let mut layout_scope = layout_owner.cleanup_scope();
        let mut big_vec = Vec::<u64>::new();
        let layout_err = layout_owner
            .reserve_vec(
                &mut big_vec,
                (usize::MAX / size_of::<u64>()) + 1,
                &mut layout_scope,
            )
            .expect_err("Layout::array::<u64> must overflow");
        assert_eq!(
            layout_err.kind,
            ErrorKind::ConfiguredLimit("N1 vector storage overflow")
        );
        assert_eq!(big_vec.capacity(), 0);
        assert_eq!(layout_req.attempt_storage_snapshot().0, 0);
        layout_scope.destroyed();
        drop(layout_owner);

        let vlen_req = request(root);
        let vlen_owner = vlen_req.begin_attempt(20, 64).expect("vec-len account");
        let mut vlen_scope = vlen_owner.cleanup_scope();
        let mut non_empty = vec![7_u8];
        let vlen_err = vlen_owner
            .reserve_vec(&mut non_empty, usize::MAX, &mut vlen_scope)
            .expect_err("1 + usize::MAX vector length must overflow");
        assert_eq!(
            vlen_err.kind,
            ErrorKind::ConfiguredLimit("N1 vector length overflow")
        );
        vlen_scope.destroyed();
        drop(vlen_owner);

        let zst_req = request(root);
        let zst_owner = zst_req.begin_attempt(20, 64).expect("zst account");
        let mut zst_box_scope = zst_owner.cleanup_scope();
        let unit_box = zst_owner
            .try_box((), &mut zst_box_scope)
            .expect("zero-sized try_box charges 1 work and 0 storage");
        drop(unit_box);
        assert_eq!(zst_req.attempt_storage_snapshot(), (0, 0, 64, 0));
        zst_box_scope.destroyed();
        let mut zst_scope = zst_owner.cleanup_scope();
        let mut zst_vec = Vec::<()>::new();
        assert_eq!(zst_vec.capacity(), usize::MAX);
        // Rust's Vec<ZST>::new() has capacity == usize::MAX, so line 924 dominates line 934.
        let zst_err = zst_owner
            .reserve_vec(&mut zst_vec, 4, &mut zst_scope)
            .expect_err("zero-sized vector allocation must reject fail-closed");
        assert_eq!(
            zst_err.kind,
            ErrorKind::Integrity("N1 vector must be fresh and empty")
        );
        zst_scope.destroyed();
        drop(zst_owner);

        let scoped_bytes_req = request(root);
        let scoped_bytes_owner = scoped_bytes_req
            .begin_attempt(20, 64)
            .expect("scoped-bytes");
        let mut scoped_bytes_scope = scoped_bytes_owner.cleanup_scope();
        scoped_bytes_scope.bytes = usize::MAX;
        assert_eq!(
            scoped_bytes_scope
                .preflight_bytes(&scoped_bytes_owner, 1)
                .unwrap_err()
                .kind,
            ErrorKind::ConfiguredLimit("N1 scoped storage overflow")
        );
        scoped_bytes_scope.bytes = 0;
        scoped_bytes_scope.destroyed();
        drop(scoped_bytes_owner);

        let alloc_cnt_req = request(root);
        let alloc_cnt_owner = alloc_cnt_req.begin_attempt(20, 64).expect("alloc-count");
        let mut alloc_cnt_scope = alloc_cnt_owner.cleanup_scope();
        alloc_cnt_scope.allocations = usize::MAX;
        assert_eq!(
            alloc_cnt_scope
                .preflight_bytes(&alloc_cnt_owner, 1)
                .unwrap_err()
                .kind,
            ErrorKind::ConfiguredLimit("N1 allocation count overflow")
        );
        alloc_cnt_scope.allocations = 0;
        alloc_cnt_scope.destroyed();
        drop(alloc_cnt_owner);

        let live_ovf_req = request(root);
        let live_ovf_owner = live_ovf_req.begin_attempt(20, 64).expect("live-overflow");
        live_ovf_req.attempt.borrow_mut().storage_live = usize::MAX;
        assert_eq!(
            live_ovf_owner.charge_storage(1).unwrap_err().kind,
            ErrorKind::ConfiguredLimit("N1 live storage overflow")
        );
        drop(live_ovf_owner);

        let rel_ovf_req = request(root);
        let rel_ovf_owner = rel_ovf_req
            .begin_attempt(20, usize::MAX)
            .expect("release-overflow");
        {
            let mut rec = rel_ovf_req.attempt.borrow_mut();
            rec.storage_live = 1;
            rec.storage_left = usize::MAX;
        }
        assert_eq!(
            rel_ovf_owner.release_destroyed(1).unwrap_err().kind,
            ErrorKind::ConfiguredLimit("N1 storage release overflow")
        );
        drop(rel_ovf_owner);

        // Subprobe D: cleanup disposal count overflow, unreconciled escrow, and live-storage close.
        let disp_ovf_req = request(root);
        let disp_ovf_owner = disp_ovf_req
            .begin_attempt(20, 0)
            .expect("disposal-overflow");
        disp_ovf_req.attempt.borrow_mut().cleanup_spent = usize::MAX;
        assert_eq!(
            disp_ovf_owner.cleanup(0, 1).unwrap_err().kind,
            ErrorKind::ConfiguredLimit("N1 cleanup count overflow")
        );
        drop(disp_ovf_owner);

        let unrec_esc_req = request(root);
        let unrec_esc_owner = unrec_esc_req
            .begin_attempt(20, 0)
            .expect("unreconciled-escrow");
        unrec_esc_owner
            .reserve_cleanup(1)
            .expect("extra unretired escrow");
        assert_eq!(
            unrec_esc_owner.finish_closed().unwrap_err().kind,
            ErrorKind::Integrity("N1 unreconciled cleanup")
        );

        let live_close_req = request(root);
        let live_close_owner = live_close_req.begin_attempt(20, 64).expect("live-at-close");
        live_close_owner
            .charge_storage(8)
            .expect("provisional 8 bytes");
        assert_eq!(
            live_close_owner.finish_closed().unwrap_err().kind,
            ErrorKind::Integrity("N1 live storage at closure")
        );
        assert_eq!(
            live_close_req.begin_attempt(20, 64).err().unwrap().kind,
            ErrorKind::Integrity("N1 prior attempt unreconciled")
        );

        // Subprobe E: seal-preflight arithmetic, distinctness, conservation, and terminal-escrow checks.
        // 1. Exact conservation positive control (99 work = 1 escrow + 1 reserve + 1 alloc + 96 preflight).
        {
            let ok_issuer = TrapRequest::new(&fixture, profile).expect("preflight exact issuer");
            let ok_live = ok_issuer
                .begin_attempt(99, 8)
                .expect("1 escrow + 1 reserve + 1 alloc + 96 preflight");
            let mut s0 = ok_live.cleanup_scope();
            let s1 = ok_live.cleanup_scope();
            let s2 = ok_live.cleanup_scope();
            s0.reserve_allocation(1).expect("reserve 1");
            let mut buf = Vec::<u64>::new();
            ok_live
                .reserve_vec(&mut buf, 1, &mut s0)
                .expect("8-byte vec");
            assert_eq!(ok_live.preflight_trap_retirement([&s0, &s1, &s2]), Ok(()));
            assert_eq!(ok_live.remaining(), (0, 0, 2));
            drop(buf);
            s2.destroyed();
            s1.destroyed();
            s0.destroyed();
            assert_eq!(ok_live.finish_closed(), Ok(()));
        }
        // 2. Zero-byte duplicate scope check (undominated by sum conservation).
        {
            let dup_issuer = TrapRequest::new(&fixture, profile).expect("dup-scope issuer");
            let dup_live = dup_issuer.begin_attempt(99, 8).expect("dup-scope account");
            let mut s0 = dup_live.cleanup_scope();
            let s1 = dup_live.cleanup_scope();
            s0.reserve_allocation(1).expect("reserve 1");
            let mut buf = Vec::<u64>::new();
            dup_live
                .reserve_vec(&mut buf, 1, &mut s0)
                .expect("8-byte vec");
            let err = dup_live
                .preflight_trap_retirement([&s0, &s1, &s1])
                .expect_err("duplicate empty scope must reject even when sums match");
            assert_eq!(err, ExecutionError::integrity("N1 trap retirement ledger"));
            drop(buf);
            s1.destroyed();
            s0.destroyed();
            assert_eq!(dup_live.finish_closed(), Err(err));
        }
        // 3. Checked-add overflows and conservation limbs inside preflight_trap_retirement.
        for case in [
            "scope_destroyed",
            "scope_allocs_gt_reserved",
            "bytes_overflow",
            "allocations_overflow",
            "reserved_overflow",
            "work_left_above_initial",
            "storage_live_mismatch",
            "missing_terminal_escrow",
            "storage_cap_mismatch",
            "cleanup_left_short",
            "cleanup_spent_overflow",
        ] {
            let p_issuer = TrapRequest::new(&fixture, profile).expect("preflight limb issuer");
            let p_live = p_issuer
                .begin_attempt(97, 8)
                .expect("97-unit preflight account");
            let mut s0 = p_live.cleanup_scope();
            let mut s1 = p_live.cleanup_scope();
            let s2 = p_live.cleanup_scope();
            match case {
                "scope_destroyed" => {
                    s0.destroyed = true;
                }
                "scope_allocs_gt_reserved" => {
                    s0.allocations = 1;
                    s0.reserved = 0;
                }
                "bytes_overflow" => {
                    s0.bytes = usize::MAX;
                    s1.bytes = 1;
                }
                "allocations_overflow" => {
                    s0.reserved = usize::MAX - 1;
                    s0.allocations = usize::MAX - 1;
                    s1.reserved = 2;
                    s1.allocations = 2;
                }
                "reserved_overflow" => {
                    s0.reserved = usize::MAX;
                }
                "work_left_above_initial" => {
                    let mut rec = p_issuer.attempt.borrow_mut();
                    rec.work_left = rec.work_initial + 97; // 194 - 96 == 98 > 97 (work_initial)
                }
                "storage_live_mismatch" => {
                    p_issuer.attempt.borrow_mut().storage_live = 8;
                }
                "missing_terminal_escrow" => {
                    p_issuer.attempt.borrow_mut().cleanup_reserved = 0;
                }
                "storage_cap_mismatch" => {
                    s0.bytes = 8;
                    let mut rec = p_issuer.attempt.borrow_mut();
                    rec.storage_live = 8;
                    rec.storage_left = 1; // 8 + 1 != storage_initial (8)
                }
                "cleanup_left_short" => {
                    s0.reserved = 1;
                    s0.allocations = 1;
                    let mut rec = p_issuer.attempt.borrow_mut();
                    rec.cleanup_reserved = 2;
                    rec.cleanup_left = 0;
                }
                "cleanup_spent_overflow" => {
                    s0.reserved = 1;
                    s0.allocations = 1;
                    let mut rec = p_issuer.attempt.borrow_mut();
                    rec.cleanup_reserved = 2;
                    rec.cleanup_spent = usize::MAX;
                }
                _ => unreachable!(),
            }
            let err = p_live
                .preflight_trap_retirement([&s0, &s1, &s2])
                .expect_err(case);
            assert_eq!(
                err,
                ExecutionError::integrity("N1 trap retirement ledger"),
                "{case}"
            );
            assert_eq!(p_live.work(0), Err(err.clone()), "{case} sticky");
            if case == "work_left_above_initial" {
                p_issuer.attempt.borrow_mut().work_left = 0;
            }
            s0.bytes = 0;
            s0.allocations = 0;
            s0.reserved = 0;
            s1.bytes = 0;
            s1.allocations = 0;
            s1.reserved = 0;
            std::mem::forget(s2);
            std::mem::forget(s1);
            std::mem::forget(s0);
            drop(p_live);
        }
        eprintln!("ACCOUNTING-001-component subprobes=A..E status=PASS");
    }

    #[test]
    #[ignore = "owner-authorized BED-038 Wave 2B UNWIND-001 component physical drop vs counted ledger probe"]
    fn unwind_001_component_reconciliation() {
        use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

        struct DropWitness<'a>(&'a AtomicUsize);
        impl Drop for DropWitness<'_> {
            fn drop(&mut self) {
                self.0.fetch_add(1, AtomicOrdering::SeqCst);
            }
        }

        let physical_drops = AtomicUsize::new(0);
        let retained = request(FunctionId(3));
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let owner = retained.begin_attempt(10, 64).expect("generation 1");
            // SAFETY: registered Vec and witness live inside this closure and drop on unwind.
            let _: Result<(), ExecutionError> = unsafe {
                owner.with_temporary_scope(|scope| {
                    scope.reserve_allocation(1)?;
                    let mut buf = Vec::<u64>::new();
                    owner.reserve_vec(&mut buf, 1, scope)?;
                    buf.push(0xdead_beef);
                    let _witness = DropWitness(&physical_drops);
                    panic!("controlled Wave 2B component unwind");
                })
            };
        }));
        assert!(caught.is_err(), "test profile must unwind");
        assert_eq!(
            physical_drops.load(AtomicOrdering::SeqCst),
            1,
            "stack locals and Vec dropped physically during unwind"
        );
        let rec = retained.attempt.borrow();
        assert_eq!(rec.phase, Phase::Closed);
        assert_eq!(rec.generation, 1);
        assert_eq!(rec.terminal_through, 1);
        assert_eq!(rec.cleanup_reserved, 0);
        assert_eq!(
            rec.storage_live, 8,
            "unproved scope leaves counted storage charged"
        );
        assert_eq!(rec.cleanup_events_len, 1);
        assert_eq!(
            rec.cleanup_events[0],
            Some(CleanupEvent {
                reserved: 1,
                allocations: 1,
                bytes: 8,
                destroyed: false,
            })
        );
        assert_eq!(
            rec.first.unwrap().error(),
            ExecutionError::integrity("N1 destruction not established")
        );
        drop(rec);
        assert_eq!(
            retained.begin_attempt(10, 64).err(),
            Some(ExecutionError::integrity("N1 prior attempt unreconciled"))
        );
        eprintln!("UNWIND-001-component physical_drops=1 storage_live=8 status=PASS");
    }
}
