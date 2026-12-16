//! Test-only mutation views for the closed accounted construction path.
//!
//! This sibling module owns the private Vec references. A plan test receives
//! only Copy-row slices or narrow core methods, so it cannot move an owned
//! buffer or nested PlanOperation out of the destruction scope.

use super::accounted_census::{ComputeDecision, NominalCensus, NominalCount, NominalTotals};
use super::accounted_occurrences::{NominalOccurrence, OrderedNominal};
use super::plan::{PlanFunction, PlanOperation};
use crate::hir::FunctionId;
use crate::mir::BasicBlockId;

pub(super) struct FaultRows<'a, T> {
    owned: &'a mut Vec<T>,
}
impl<'a, T> FaultRows<'a, T> {
    pub(super) fn new(owned: &'a mut Vec<T>) -> Self {
        Self { owned }
    }
    pub(super) fn pop(&mut self) -> Option<T> {
        self.owned.pop()
    }
}
impl<T> std::ops::Deref for FaultRows<'_, T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        self.owned.as_slice()
    }
}
impl<T> std::ops::DerefMut for FaultRows<'_, T> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.owned.as_mut_slice()
    }
}

pub(super) struct CoreFault<'a> {
    functions: &'a mut [PlanFunction],
    operations: &'a mut Vec<PlanOperation>,
    request_id: &'a mut u64,
    visible_operations: &'a mut usize,
}
impl<'a> CoreFault<'a> {
    pub(super) fn new(
        functions: &'a mut [PlanFunction],
        operations: &'a mut Vec<PlanOperation>,
        request_id: &'a mut u64,
        visible_operations: &'a mut usize,
    ) -> Self {
        Self {
            functions,
            operations,
            request_id,
            visible_operations,
        }
    }
    pub(super) fn omit_last_operation(&mut self) {
        *self.visible_operations -= 1;
    }
    pub(super) fn swap_operations(&mut self, left: usize, right: usize) {
        self.operations.swap(left, right);
    }
    pub(super) fn set_contract_site(&mut self, index: usize, site: Option<usize>) {
        self.operations[index].contract_site = site;
    }
    pub(super) fn set_operation_function(&mut self, index: usize, function: FunctionId) {
        self.operations[index].function = function;
    }
    pub(super) fn set_block_id(&mut self, function: usize, block: usize, id: BasicBlockId) {
        self.functions[function].blocks[block].id = id;
    }
    pub(super) fn advance_origin(&mut self, index: usize) {
        self.operations[index].origin.start += 1;
    }
    pub(super) fn set_request_id(&mut self, id: u64) {
        *self.request_id = id;
    }
}

pub(super) struct CensusFault<'a> {
    pub(super) rows: FaultRows<'a, NominalCount>,
    pub(super) decisions: FaultRows<'a, ComputeDecision>,
    pub(super) totals: &'a mut NominalTotals,
    pub(super) request_id: &'a mut u64,
    pub(super) attempt_id: &'a mut u64,
    pub(super) root: &'a mut FunctionId,
}
impl<'a> CensusFault<'a> {
    pub(super) fn new(census: &'a mut NominalCensus) -> Self {
        Self {
            rows: FaultRows::new(&mut census.rows),
            decisions: FaultRows::new(&mut census.decisions),
            totals: &mut census.totals,
            request_id: &mut census.request_id,
            attempt_id: &mut census.attempt_id,
            root: &mut census.root,
        }
    }
}

pub(super) struct OrderedFault<'a> {
    pub(super) rows: FaultRows<'a, NominalOccurrence>,
    pub(super) request_id: &'a mut u64,
    pub(super) attempt_id: &'a mut u64,
    pub(super) root: &'a mut FunctionId,
}
impl<'a> OrderedFault<'a> {
    pub(super) fn new(ordered: &'a mut OrderedNominal) -> Self {
        Self {
            rows: FaultRows::new(&mut ordered.rows),
            request_id: &mut ordered.request_id,
            attempt_id: &mut ordered.attempt_id,
            root: &mut ordered.root,
        }
    }
}
