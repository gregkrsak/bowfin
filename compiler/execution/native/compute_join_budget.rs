//! Construction-work and exact retained scratch for the joined compute check.
//! All allocations are charged to the caller's existing attempt. A scope
//! retains their reservation until all its scratch is destroyed.

use std::{
    cell::RefCell,
    cmp::Ordering,
    mem::size_of,
    ops::{Deref, DerefMut},
};

use super::fixture::{Attempt, CleanupScope};
use crate::execution::ExecutionError;

pub(super) struct Budget<'scope, 'attempt, 'request> {
    attempt: &'attempt Attempt<'request>,
    cleanup: RefCell<&'scope mut CleanupScope<'attempt, 'request>>,
}

/// Only unit may leave the scope. Scratch borrows the supplied budget.
///
/// # Safety
/// All scratch allocated by `build` must actually be dropped before it
/// returns, including on error. The lifetime prevents ordinary escape but
/// does not prevent deliberately leaking an allocation.
pub(super) unsafe fn with_budget<'request>(
    attempt: &Attempt<'request>,
    build: impl FnOnce(&Budget<'_, '_, 'request>) -> Result<(), ExecutionError>,
) -> Result<(), ExecutionError> {
    attempt.work(0)?;
    // SAFETY: enforce the shared scope's destruction premise through the
    // caller's stated invariant and lifetime-bound scratch wrappers.
    unsafe {
        attempt.with_temporary_scope(|cleanup| {
            let budget = Budget {
                attempt,
                cleanup: RefCell::new(cleanup),
            };
            build(&budget)
        })
    }
}

impl Budget<'_, '_, '_> {
    pub(super) fn require_attempt(&self, attempt: &Attempt<'_>) -> Result<(), ExecutionError> {
        if !std::ptr::eq(self.attempt, attempt) {
            return Err(ExecutionError::integrity("N1 foreign construction budget"));
        }
        self.work(0)
    }

    #[track_caller]
    pub(super) fn work(&self, units: usize) -> Result<(), ExecutionError> {
        self.attempt.work(units)
    }

    pub(super) fn preflight_trap_retirement(
        &self,
        contract: &CleanupScope<'_, '_>,
        lowering: &CleanupScope<'_, '_>,
    ) -> Result<(), ExecutionError> {
        let representation = self.cleanup.borrow();
        self.attempt
            .preflight_trap_retirement([contract, lowering, &**representation])
    }

    /// Allocate exactly one bounded flat buffer. Copy elements cannot own
    /// additional allocations hidden from this scope.
    pub(super) fn buffer<T: Copy>(&self, capacity: usize) -> Result<Buffer<'_, T>, ExecutionError> {
        let mut cleanup = self.cleanup.borrow_mut();
        if capacity != 0 {
            cleanup.reserve_allocation(1)?;
        }
        let mut values = Vec::new();
        self.attempt
            .reserve_vec(&mut values, capacity, &mut cleanup)?;
        Ok(Buffer {
            attempt: self.attempt,
            values,
            capacity,
        })
    }

    /// Place fixed-size retained scratch under the same storage cap. The
    /// caller must charge any work used to construct the supplied value.
    pub(super) fn boxed<T: Copy>(&self, value: T) -> Result<Scratch<'_, T>, ExecutionError> {
        let mut cleanup = self.cleanup.borrow_mut();
        if size_of::<T>() != 0 {
            cleanup.reserve_allocation(1)?;
        }
        let value = self.attempt.try_box(value, &mut cleanup)?;
        Ok(Scratch {
            value,
            _attempt: self.attempt,
        })
    }

    /// A bounded stable sort for small descriptor slices. Each comparison
    /// and each swap is paid before it runs. No hidden sort allocation or
    /// comparison after a debit failure is permitted.
    pub(super) fn sort_by<T>(
        &self,
        values: &mut [T],
        compare: impl Fn(&T, &T) -> Ordering,
    ) -> Result<(), ExecutionError> {
        self.work(0)?;
        for right in 1..values.len() {
            self.work(1)?;
            let mut current = right;
            while current > 0 {
                self.work(1)?;
                if compare(&values[current - 1], &values[current]) != Ordering::Greater {
                    break;
                }
                self.work(1)?;
                values.swap(current - 1, current);
                current -= 1;
            }
        }
        Ok(())
    }
}

pub(super) struct Buffer<'budget, T> {
    attempt: &'budget Attempt<'budget>,
    values: Vec<T>,
    capacity: usize,
}

impl<T: Copy> Buffer<'_, T> {
    pub(super) fn len(&self) -> usize {
        self.values.len()
    }

    pub(super) fn as_slice(&self) -> &[T] {
        &self.values
    }

    pub(super) fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.values
    }

    pub(super) fn push(&mut self, value: T) -> Result<(), ExecutionError> {
        self.extend_from_slice(std::slice::from_ref(&value))
    }

    /// A work unit covers one copied element. Check the whole batch before
    /// appending so a denied debit cannot publish a partial row or encoding.
    pub(super) fn extend_from_slice(&mut self, values: &[T]) -> Result<(), ExecutionError> {
        self.attempt.work(values.len())?;
        if values.len() > self.capacity - self.values.len() {
            return Err(self.attempt.fail(ExecutionError::integrity(
                "N1 compute join scratch capacity mismatch",
            )));
        }
        self.values.extend_from_slice(values);
        Ok(())
    }
}

pub(super) struct Scratch<'budget, T> {
    value: Box<T>,
    _attempt: &'budget Attempt<'budget>,
}

impl<T> Deref for Scratch<'_, T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.value
    }
}

impl<T> DerefMut for Scratch<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.value
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        execution::{
            native::fixture::{Fixture, Request},
            ErrorKind,
        },
        hir::FunctionId,
    };
    use std::cell::Cell;

    fn request() -> Request {
        Request::new(
            Fixture::prepare(Fixture::frozen_bytes()).unwrap(),
            FunctionId(2),
        )
        .unwrap()
    }

    fn run<'request>(
        attempt: &Attempt<'request>,
        build: impl FnOnce(&Budget<'_, '_, 'request>) -> Result<(), ExecutionError>,
    ) -> Result<(), ExecutionError> {
        // SAFETY: the three test callbacks keep all scratch in local values
        // and return only the success or error status.
        unsafe { with_budget(attempt, build) }
    }

    fn checked_projection(budget: &Budget<'_, '_, '_>) -> Result<(), ExecutionError> {
        let mut rows = budget.buffer::<u32>(3)?;
        rows.extend_from_slice(&[3, 1, 2])?;
        budget.sort_by(rows.as_mut_slice(), u32::cmp)?;
        let mut cursor = budget.boxed(0_u32)?;
        let mut encoded = budget.buffer::<u8>(12)?;
        for (index, row) in rows.as_slice().iter().enumerate() {
            budget.work(1)?;
            if *row != index as u32 + 1 {
                return Err(ExecutionError::integrity("N1 compute join control order"));
            }
            encoded.extend_from_slice(&row.to_le_bytes())?;
            *cursor += 1;
        }
        budget.work(encoded.len())?;
        if encoded.as_slice() != [1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0] || *cursor != 3 {
            return Err(ExecutionError::integrity(
                "N1 compute join control encoding",
            ));
        }
        Ok(())
    }

    #[test]
    fn compute_join_budget_exact_work_storage_and_sticky_cleanup() {
        // Terminal (1), 3 cleanup escrows and allocation debits (6), 3 row
        // copies (3), 2 sort passes with 3 comparisons and 2 swaps (7), 3
        // row checks (3), 12 byte writes (12), and 12 comparisons (12).
        const WORK: usize = 44;
        const STORAGE: usize = 28;
        let request = request();
        let attempt = request.begin_attempt(WORK, STORAGE).unwrap();
        run(&attempt, checked_projection).unwrap();
        assert_eq!(attempt.remaining().0, 0);
        assert_eq!(request.attempt_storage_snapshot(), (0, STORAGE, STORAGE, 3));
        attempt.finish_closed().unwrap();

        for (work, storage, kind, peak, disposed) in [
            (WORK - 1, STORAGE, "N1 attempt work", STORAGE, 3),
            (WORK, STORAGE - 1, "N1 attempt storage", 16, 2),
        ] {
            let attempt = request.begin_attempt(work, storage).unwrap();
            let error = run(&attempt, checked_projection).unwrap_err();
            assert_eq!(error.kind, ErrorKind::ConfiguredLimit(kind));
            assert_eq!(
                request.attempt_storage_snapshot(),
                (0, peak, storage, disposed)
            );
            let remaining = attempt.remaining();
            let ran = Cell::new(false);
            assert_eq!(
                run(&attempt, |_| {
                    ran.set(true);
                    Ok(())
                }),
                Err(error.clone())
            );
            assert!(!ran.get());
            assert_eq!(attempt.remaining(), remaining);
            assert_eq!(attempt.finish_closed(), Err(error));
        }
    }

    #[test]
    fn compute_join_budget_retains_first_integrity_error_and_releases_scratch() {
        let request = request();
        let attempt = request.begin_attempt(100, 16).unwrap();
        let error = run(&attempt, |budget| {
            let mut rows = budget.buffer::<u64>(2)?;
            rows.push(41)?;
            let error = rows.extend_from_slice(&[42, 43]).unwrap_err();
            assert_eq!(rows.as_slice(), &[41]);
            Err(error)
        })
        .unwrap_err();
        assert_eq!(
            error.kind,
            ErrorKind::Integrity("N1 compute join scratch capacity mismatch")
        );
        assert_eq!(request.attempt_storage_snapshot(), (0, 16, 16, 1));
        let remaining = attempt.remaining();
        assert_eq!(attempt.work(usize::MAX), Err(error.clone()));
        assert_eq!(attempt.remaining(), remaining);
        assert_eq!(attempt.finish_closed(), Err(error));
    }
}
