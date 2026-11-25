//! Exact value and mutation expectations derived from the retained compute MIR.
//! A candidate template, cut, color or observed slot never selects these values.

use super::{
    compute_join_budget::{Budget, Buffer, Scratch},
    plan::{NativePlanV1, PlanRole, SlotValueKind},
};
use crate::{
    execution::{
        contract::{Contract, Role},
        ExecutionError,
    },
    hir::{
        BinaryOp, ExprKind, ExprType, FieldId, FunctionId, Place, RangeTypeId, RecordId, TypedExpr,
        ValueType,
    },
    mir::{BasicBlockId, Statement, Terminator},
};

const OPERATIONS: usize = 40;
const MAX_OCCURRENCES: usize = 65;
const MUTATION_SITES: usize = 3;
const RAW: u32 = 0xffff_fffd;
const BOOL: u32 = 0xffff_fffe;
const RECORD: u32 = 0x8000_0000;
const ABSENT: usize = usize::MAX;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 independent compute slot payload")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Value {
    pub(super) bits: [u64; 2],
    pub(super) nominal: u32,
    pub(super) kind: SlotValueKind,
}

impl Value {
    fn scalar(kind: SlotValueKind, nominal: u32, bits: u64) -> Self {
        Self {
            kind,
            nominal,
            bits: [bits, 0],
        }
    }

    fn boolean(value: bool) -> Self {
        Self::scalar(SlotValueKind::Bool, BOOL, u64::from(value))
    }

    fn record(record: RecordId, bits: [u64; 2]) -> Result<Self, ExecutionError> {
        Ok(Self {
            bits,
            nominal: record_tag(record)?,
            kind: SlotValueKind::State,
        })
    }
}

fn record_tag(record: RecordId) -> Result<u32, ExecutionError> {
    u32::try_from(record.0)
        .ok()
        .filter(|&id| id < RECORD)
        .map(|id| RECORD | id)
        .ok_or_else(invalid)
}

#[derive(Clone, Copy)]
struct ValueAt {
    activation: u32,
    value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Mutation {
    pub(super) before: Value,
    pub(super) after: Value,
    pub(super) owner: usize,
    pub(super) rhs: usize,
    pub(super) field: u16,
    pub(super) mask_before: u16,
    pub(super) mask_after: u16,
}

pub(super) struct Oracle<'a> {
    values: Buffer<'a, Option<ValueAt>>,
    mutations: Buffer<'a, Option<Mutation>>,
    mutation_sites: Scratch<'a, [usize; OPERATIONS]>,
}

fn position(site: usize, occurrence: u32, sites: usize) -> Result<usize, ExecutionError> {
    let ordinal = usize::try_from(occurrence).map_err(|_| invalid())?;
    if site >= sites || !(1..=MAX_OCCURRENCES).contains(&ordinal) {
        return Err(invalid());
    }
    Ok(site * MAX_OCCURRENCES + ordinal - 1)
}

impl<'a> Oracle<'a> {
    pub(super) fn build(
        plan: &NativePlanV1<'_>,
        retained: &Contract<'_>,
        budget: &'a Budget<'_, '_, '_>,
    ) -> Result<Self, ExecutionError> {
        let source = Source::new(plan, retained, budget)?;
        let mut values = budget.buffer(OPERATIONS * MAX_OCCURRENCES)?;
        let mut mutations = budget.buffer(MUTATION_SITES * MAX_OCCURRENCES)?;
        for _ in 0..OPERATIONS * MAX_OCCURRENCES {
            values.push(None)?;
        }
        for _ in 0..MUTATION_SITES * MAX_OCCURRENCES {
            mutations.push(None)?;
        }
        budget.work(OPERATIONS)?;
        let mut oracle = Self {
            values,
            mutations,
            mutation_sites: budget.boxed([ABSENT; OPERATIONS])?,
        };
        budget.work(OPERATIONS + MUTATION_SITES)?;
        let mut state = budget.boxed(WalkState {
            values: [0; OPERATIONS],
            mutations: [0; MUTATION_SITES],
            mutation_sites: 0,
            next_activation: 1,
        })?;
        let delivered = oracle.function(&source, &mut state, retained.entry(), None, 1)?;
        budget.work(OPERATIONS + MUTATION_SITES)?;
        if state.next_activation != 67
            || state.values.into_iter().sum::<u32>() != 1_222
            || state.mutation_sites != MUTATION_SITES
            || state.mutations.into_iter().sum::<u32>() != 128
            || delivered != Value::record(RecordId(0), [140, 0])?
        {
            return Err(invalid());
        }
        Ok(oracle)
    }

    pub(super) fn value(
        &self,
        site: usize,
        occurrence: u32,
        activation: u32,
    ) -> Result<Value, ExecutionError> {
        self.values.as_slice()[position(site, occurrence, OPERATIONS)?]
            .filter(|row| row.activation == activation)
            .map(|row| row.value)
            .ok_or_else(invalid)
    }

    pub(super) fn mutation(
        &self,
        site: usize,
        occurrence: u32,
    ) -> Result<Mutation, ExecutionError> {
        let row = self.mutation_sites.get(site).copied().ok_or_else(invalid)?;
        self.mutations.as_slice()[position(row, occurrence, MUTATION_SITES)?].ok_or_else(invalid)
    }

    fn publish(
        &mut self,
        source: &Source<'_, '_, '_, '_, '_>,
        state: &mut WalkState,
        site: usize,
        activation: u32,
        value: Value,
    ) -> Result<Evaluated, ExecutionError> {
        source.budget.work(1)?;
        let counter = state.values.get_mut(site).ok_or_else(invalid)?;
        *counter = counter.checked_add(1).ok_or_else(invalid)?;
        let slot = &mut self.values.as_mut_slice()[position(site, *counter, OPERATIONS)?];
        if slot.replace(ValueAt { activation, value }).is_some() {
            return Err(invalid());
        }
        Ok(Evaluated { site, value })
    }

    fn mutate(
        &mut self,
        source: &Source<'_, '_, '_, '_, '_>,
        state: &mut WalkState,
        site: usize,
        owner: &mut Evaluated,
        field: (usize, RangeTypeId),
        rhs: Evaluated,
    ) -> Result<(), ExecutionError> {
        source.budget.work(1)?;
        let (index, ty) = field;
        source.require_type(rhs.value, ExprType::Range(ty))?;
        let mapped = self.mutation_sites.get_mut(site).ok_or_else(invalid)?;
        if *mapped == ABSENT {
            *mapped = state.mutation_sites;
            state.mutation_sites = state.mutation_sites.checked_add(1).ok_or_else(invalid)?;
        }
        let row = *mapped;
        let before = owner.value;
        owner.value.bits[index] = rhs.value.bits[0];
        let mutation = Mutation {
            before,
            after: owner.value,
            owner: owner.site,
            rhs: rhs.site,
            field: u16::try_from(index).map_err(|_| invalid())?,
            mask_before: 3,
            mask_after: 3,
        };
        let counter = state.mutations.get_mut(row).ok_or_else(invalid)?;
        *counter = counter.checked_add(1).ok_or_else(invalid)?;
        if self.mutations.as_mut_slice()[position(row, *counter, MUTATION_SITES)?]
            .replace(mutation)
            .is_some()
        {
            return Err(invalid());
        }
        Ok(())
    }

    fn evaluate(
        &mut self,
        source: &Source<'_, '_, '_, '_, '_>,
        state: &mut WalkState,
        frame: &mut Frame,
        expression: &TypedExpr,
        depth: u8,
    ) -> Result<Evaluated, ExecutionError> {
        source.budget.work(1)?;
        if depth > 4 {
            return Err(invalid());
        }
        let site = source.expression(expression)?;
        let value = match &expression.kind {
            ExprKind::IntegerLiteral(value) => {
                Value::scalar(SlotValueKind::Range, RAW, *value as u64)
            }
            ExprKind::FormedRangeLiteral(value) => {
                source.range(expression.ty, i128::from(*value))?
            }
            ExprKind::Local(local) => {
                let slot = frame.locals.get_mut(local.0).ok_or_else(invalid)?;
                if matches!(expression.ty, ExprType::Record(_)) {
                    slot.take().ok_or_else(invalid)?.value
                } else {
                    slot.ok_or_else(invalid)?.value
                }
            }
            ExprKind::Parameter(parameter) => {
                frame
                    .parameter
                    .filter(|(id, _)| id == parameter)
                    .ok_or_else(invalid)?
                    .1
            }
            ExprKind::CopyFieldRead {
                owner: Place::Local(local),
                record,
                field,
            } => {
                let owner = frame
                    .locals
                    .get(local.0)
                    .and_then(|slot| *slot)
                    .ok_or_else(invalid)?
                    .value;
                source.require_type(owner, ExprType::Record(*record))?;
                let (index, ty) = source.field(*record, *field)?;
                source.range(ExprType::Range(ty), i128::from(owner.bits[index] as i64))?
            }
            ExprKind::RecordConstruct { record, fields } => {
                let [first, second] = fields.as_slice() else {
                    return Err(invalid());
                };
                let mut bits = [0; 2];
                let mut mask = 0u8;
                for initializer in [first, second] {
                    source.budget.work(1)?;
                    let (index, ty) = source.field(*record, initializer.field)?;
                    let value = self
                        .evaluate(source, state, frame, &initializer.value, depth + 1)?
                        .value;
                    source.require_type(value, ExprType::Range(ty))?;
                    if mask & (1 << index) != 0 {
                        return Err(invalid());
                    }
                    mask |= 1 << index;
                    bits[index] = value.bits[0];
                }
                Value::record(*record, bits)?
            }
            ExprKind::Call {
                function,
                arguments,
            } => {
                let argument = match arguments.as_slice() {
                    [] => None,
                    [value] => Some(self.evaluate(source, state, frame, value, depth + 1)?.value),
                    _ => return Err(invalid()),
                };
                self.function(source, state, *function, argument, frame.call_depth + 1)?
            }
            ExprKind::Binary { op, left, right } => {
                let left = self.evaluate(source, state, frame, left, depth + 1)?.value;
                let right = self.evaluate(source, state, frame, right, depth + 1)?.value;
                if left.kind != SlotValueKind::Range
                    || right.kind != SlotValueKind::Range
                    || (left.nominal != RAW
                        && right.nominal != RAW
                        && left.nominal != right.nominal)
                {
                    return Err(invalid());
                }
                let lhs = i128::from(left.bits[0] as i64);
                let rhs = i128::from(right.bits[0] as i64);
                match op {
                    BinaryOp::Subtract => {
                        source.range(expression.ty, lhs.checked_sub(rhs).ok_or_else(invalid)?)?
                    }
                    BinaryOp::LessEqual => Value::boolean(lhs <= rhs),
                    _ => return Err(invalid()),
                }
            }
            _ => return Err(invalid()),
        };
        source.require_type(value, expression.ty)?;
        self.publish(source, state, site, frame.activation, value)
    }

    fn function(
        &mut self,
        source: &Source<'_, '_, '_, '_, '_>,
        state: &mut WalkState,
        function: FunctionId,
        argument: Option<Value>,
        depth: u8,
    ) -> Result<Value, ExecutionError> {
        source.budget.work(1)?;
        if depth > 2 || state.next_activation >= 67 {
            return Err(invalid());
        }
        let activation = state.next_activation;
        state.next_activation += 1;
        let executable = source.retained.executable;
        let mir = executable.function_with_work(function, || source.budget.work(1))?;
        let definition = executable
            .program
            .functions()
            .get(function.0)
            .and_then(|definition| definition.as_ordinary())
            .ok_or_else(invalid)?;
        let parameter = match (definition.parameters.as_slice(), argument) {
            ([], None) => None,
            ([id], Some(value)) => {
                let parameter = executable
                    .program
                    .parameters()
                    .get(id.0)
                    .filter(|parameter| parameter.id == *id && parameter.function == function)
                    .ok_or_else(invalid)?;
                let crate::hir::ParameterType::Value(ValueType::Range(ty)) = parameter.ty else {
                    return Err(invalid());
                };
                source.require_type(value, ExprType::Range(ty))?;
                self.publish(source, state, source.entry(function)?, activation, value)?;
                Some((*id, value))
            }
            _ => return Err(invalid()),
        };
        source.budget.work(2)?;
        let mut frame = source.budget.boxed(Frame {
            activation,
            call_depth: depth,
            parameter,
            locals: [None; 2],
        })?;
        let mut current = mir.entry();
        for _ in 0..400 {
            source.budget.work(1)?;
            if current.0 >= mir.blocks().len() {
                return Err(invalid());
            }
            let block = mir.block(current);
            for (index, statement) in block.statements().iter().enumerate() {
                let site = source.operation(function, current, index, Role::Statement)?;
                match statement {
                    Statement::Let {
                        local, initializer, ..
                    } => {
                        let value = self
                            .evaluate(source, state, &mut frame, initializer, 1)?
                            .value;
                        let binding = self.publish(source, state, site, activation, value)?;
                        *frame.locals.get_mut(local.0).ok_or_else(invalid)? = Some(binding);
                    }
                    Statement::CopyFieldAssign {
                        owner,
                        record,
                        field,
                        value,
                        ..
                    } => {
                        let rhs = self.evaluate(source, state, &mut frame, value, 1)?;
                        let owner = frame
                            .locals
                            .get_mut(owner.0)
                            .and_then(Option::as_mut)
                            .ok_or_else(invalid)?;
                        source.require_type(owner.value, ExprType::Record(*record))?;
                        self.mutate(
                            source,
                            state,
                            site,
                            owner,
                            source.field(*record, *field)?,
                            rhs,
                        )?;
                    }
                    _ => return Err(invalid()),
                }
            }
            let terminal = source.operation(
                function,
                current,
                block.statements().len(),
                Role::Terminator,
            )?;
            current = match block.terminator() {
                Terminator::Goto { target } => *target,
                Terminator::Branch {
                    condition,
                    then_target,
                    else_target,
                } => {
                    let value = self
                        .evaluate(source, state, &mut frame, condition, 1)?
                        .value;
                    match value {
                        v if v == Value::boolean(true) => *then_target,
                        v if v == Value::boolean(false) => *else_target,
                        _ => return Err(invalid()),
                    }
                }
                Terminator::Return { value } => {
                    let value = self.evaluate(source, state, &mut frame, value, 1)?.value;
                    let ty = match definition.return_type.ok_or_else(invalid)? {
                        ValueType::Range(id) => ExprType::Range(id),
                        ValueType::Record(id) => ExprType::Record(id),
                        _ => return Err(invalid()),
                    };
                    source.require_type(value, ty)?;
                    if function == source.retained.entry() {
                        self.publish(source, state, terminal, activation, value)?;
                    }
                    return Ok(value);
                }
                _ => return Err(invalid()),
            };
        }
        Err(invalid())
    }
}

#[derive(Clone, Copy)]
struct Evaluated {
    site: usize,
    value: Value,
}

#[derive(Clone, Copy)]
struct Frame {
    activation: u32,
    call_depth: u8,
    parameter: Option<(crate::hir::ParameterId, Value)>,
    locals: [Option<Evaluated>; 2],
}

#[derive(Clone, Copy)]
struct WalkState {
    values: [u32; OPERATIONS],
    mutations: [u32; MUTATION_SITES],
    mutation_sites: usize,
    next_activation: u32,
}

#[derive(Clone, Copy)]
struct SourceMap {
    by_contract: [usize; OPERATIONS],
    entries: [usize; 3],
}

struct Source<'a, 's, 'b, 'c, 'd> {
    retained: &'a Contract<'s>,
    budget: &'a Budget<'b, 'c, 'd>,
    map: Scratch<'a, SourceMap>,
}

impl<'a, 's, 'b, 'c, 'd> Source<'a, 's, 'b, 'c, 'd> {
    fn new(
        plan: &NativePlanV1<'_>,
        retained: &'a Contract<'s>,
        budget: &'a Budget<'b, 'c, 'd>,
    ) -> Result<Self, ExecutionError> {
        budget.work(1)?;
        if !std::ptr::eq(plan.executable, retained.executable)
            || plan.root != retained.entry()
            || plan.operations.len() != OPERATIONS
            || retained.sites().len() != OPERATIONS - 3
        {
            return Err(invalid());
        }
        budget.work(OPERATIONS + 3)?;
        let mut map = budget.boxed(SourceMap {
            by_contract: [ABSENT; OPERATIONS],
            entries: [ABSENT; 3],
        })?;
        for (index, op) in plan.operations.iter().enumerate() {
            budget.work(1)?;
            let mapped = if op.role == PlanRole::Entry {
                let original = retained
                    .executable
                    .function_with_work(op.function, || budget.work(1))?;
                if op.contract_site.is_some()
                    || op.block != original.entry()
                    || op.statement != ABSENT
                {
                    return Err(invalid());
                }
                map.entries.get_mut(op.function.0).ok_or_else(invalid)?
            } else {
                let contract = op.contract_site.ok_or_else(invalid)?;
                let site = retained.sites().get(contract).ok_or_else(invalid)?;
                let role = match site.role {
                    Role::Statement => PlanRole::Statement,
                    Role::Terminator => PlanRole::Terminator,
                    Role::Expression => PlanRole::Expression,
                };
                if (op.function, op.block, op.statement, op.role)
                    != (site.function, site.block, site.statement, role)
                {
                    return Err(invalid());
                }
                &mut map.by_contract[contract]
            };
            if *mapped != ABSENT {
                return Err(invalid());
            }
            *mapped = index;
        }
        Ok(Self {
            retained,
            budget,
            map,
        })
    }

    fn entry(&self, function: FunctionId) -> Result<usize, ExecutionError> {
        self.budget.work(1)?;
        self.map
            .entries
            .get(function.0)
            .copied()
            .filter(|&site| site != ABSENT)
            .ok_or_else(invalid)
    }

    fn at(&self, site: usize) -> Result<usize, ExecutionError> {
        self.budget.work(1)?;
        self.map
            .by_contract
            .get(site)
            .copied()
            .filter(|&site| site != ABSENT)
            .ok_or_else(invalid)
    }

    fn operation(
        &self,
        function: FunctionId,
        block: BasicBlockId,
        statement: usize,
        role: Role,
    ) -> Result<usize, ExecutionError> {
        for (ordinal, site) in self.retained.sites().iter().enumerate() {
            self.budget.work(1)?;
            if (site.function, site.block, site.statement, site.role)
                == (function, block, statement, role)
            {
                return self.at(ordinal);
            }
        }
        Err(invalid())
    }

    fn expression(&self, expression: &TypedExpr) -> Result<usize, ExecutionError> {
        for &(candidate, site) in self.retained.expressions() {
            self.budget.work(1)?;
            if std::ptr::eq(candidate, expression) {
                return self.at(site);
            }
        }
        Err(invalid())
    }

    fn field(
        &self,
        record: RecordId,
        field: FieldId,
    ) -> Result<(usize, RangeTypeId), ExecutionError> {
        self.budget.work(2)?;
        let program = &self.retained.executable.program;
        let metadata = program
            .fields()
            .get(field.0)
            .filter(|f| f.id == field && f.record == record)
            .ok_or_else(invalid)?;
        let declaration = program
            .records()
            .get(record.0)
            .filter(|r| r.id == record && r.fields.len() == 2)
            .ok_or_else(invalid)?;
        for (index, &id) in declaration.fields.iter().enumerate() {
            self.budget.work(1)?;
            if id == field {
                return Ok((index, metadata.range_type().ok_or_else(invalid)?));
            }
        }
        Err(invalid())
    }

    fn range(&self, ty: ExprType, value: i128) -> Result<Value, ExecutionError> {
        self.budget.work(1)?;
        let ExprType::Range(range) = ty else {
            return Err(invalid());
        };
        let r = self
            .retained
            .executable
            .program
            .ranges()
            .get(range.0)
            .filter(|r| r.id == range)
            .ok_or_else(invalid)?;
        if !(i128::from(r.min)..=i128::from(r.max)).contains(&value) {
            return Err(invalid());
        }
        let nominal = u32::try_from(range.0).map_err(|_| invalid())?;
        let value = i64::try_from(value).map_err(|_| invalid())?;
        Ok(Value::scalar(SlotValueKind::Range, nominal, value as u64))
    }

    fn require_type(&self, value: Value, ty: ExprType) -> Result<(), ExecutionError> {
        self.budget.work(1)?;
        let expected = match ty {
            ExprType::IntegerLiteral => (SlotValueKind::Range, RAW),
            ExprType::Bool => (SlotValueKind::Bool, BOOL),
            ExprType::Range(range) => (
                SlotValueKind::Range,
                u32::try_from(range.0).map_err(|_| invalid())?,
            ),
            ExprType::Record(record) => (SlotValueKind::State, record_tag(record)?),
            _ => return Err(invalid()),
        };
        if (value.kind, value.nominal) != expected {
            return Err(invalid());
        }
        Ok(())
    }
}

#[test]
fn compute_slot_payloads_derive_both_arms_and_exact_owned_values_from_original_mir() {
    use super::{
        admit,
        compute_join_budget::with_budget,
        fixture::{Fixture, Request},
        plan,
    };
    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let request = Request::new(fixture, root).unwrap();
    let retained = admit::admit(request.fixture(), root).unwrap();
    let plan = plan::lower(request.fixture(), &retained).unwrap();
    let attempt = request.begin_attempt(400_000, 300_000).unwrap();

    // SAFETY: all oracle scratch is dropped within the callback and only
    // its result status escapes.
    unsafe {
        with_budget(&attempt, |budget| {
            let oracle = Oracle::build(&plan, &retained, budget)?;
            assert_eq!(oracle.value(39, 1, 3)?.bits, [(-3_i64) as u64, 0]);
            assert_eq!(oracle.value(39, 1, 3)?.nominal, RAW);
            assert_eq!(oracle.value(38, 1, 3)?.nominal, 0);
            assert!(oracle.value(39, 1, 4).is_err());
            assert_eq!(
                oracle.value(32, 1, 2)?,
                Value::record(RecordId(0), [10, 64])?
            );
            assert_eq!(oracle.value(8, 64, 1)?.bits, [141, 0]);
            assert_eq!(oracle.value(15, 1, 1)?.bits, [140, 0]);
            let first = oracle.mutation(17, 1)?;
            assert_eq!((first.before.bits, first.after.bits), ([10, 64], [13, 64]));
            assert_eq!((first.owner, first.field, first.rhs), (1, 0, 18));
            assert!(oracle.mutation(17, 3).is_err());
            let last_x = oracle.mutation(20, 62)?;
            assert_eq!(
                (last_x.before.bits, last_x.after.bits),
                ([138, 1], [140, 1])
            );
            let last_left = oracle.mutation(25, 64)?;
            assert_eq!(
                (last_left.before.bits, last_left.after.bits),
                ([140, 1], [140, 0])
            );
            assert_eq!(
                (last_left.mask_before, last_left.mask_after, last_left.field),
                (3, 3, 1)
            );
            Ok(())
        })
    }
    .unwrap();
    attempt.finish_closed().unwrap();
}
