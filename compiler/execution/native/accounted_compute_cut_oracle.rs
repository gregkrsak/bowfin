//! Independent nominal compute cut validation from the original admitted MIR.
//!
//! The already checked reach order selects each canonical branch. This walk
//! expands its scheduling and storage consequences without reading candidate
//! Machine rows or evaluating the scalar program. Candidate cuts are consumed
//! only for comparison. All scratch state has fixed size.

use super::super::contract::Role;
use super::super::ExecutionError;
use super::accounted_compute_cut_ledger::{ComputeCut, CutSite};
use super::accounted_machine_next::NextGate;
use super::accounted_occurrences::{NominalOccurrence, OrderedNominal};
use super::admit::AdmittedAttempt;
use super::plan::PlanRole;
use crate::ast::BinaryOp;
use crate::hir::{ExprKind, ExprType, FunctionId, LocalId, ParameterId, Place, TypedExpr};
use crate::lexer::Span;
use crate::mir::{BasicBlockId, MirFunction, Statement, Terminator};

const ROOT: FunctionId = FunctionId(2);
const CUTS: [usize; 4] = [1_675, 66, 1_092, 1_425];
// Fuel, call depth, expression depth, storage through the third joined Goto.
pub(super) const THIRD_BACKEDGE_CUTS: [usize; 4] = [83, 5, 51, 77];

fn mismatch() -> ExecutionError {
    ExecutionError::integrity("N1 original compute EV2 cut ledger")
}

fn require(condition: bool) -> Result<(), ExecutionError> {
    if condition {
        Ok(())
    } else {
        Err(mismatch())
    }
}

#[derive(Clone, Copy)]
struct Location {
    function: FunctionId,
    block: BasicBlockId,
    statement: usize,
    activation: u32,
}

#[derive(Clone, Copy)]
struct Local {
    id: LocalId,
    // An unpublished or moved value has no payload, including no scalar.
    payload: Option<u64>,
}

struct Frame {
    parameter: Option<ParameterId>,
    locals: [Option<Local>; 2],
    local_count: usize,
}

struct JoinedBackedge {
    join: BasicBlockId,
    header: BasicBlockId,
    state: LocalId,
    next: LocalId,
    remaining: u8,
}

impl JoinedBackedge {
    fn from_original(
        admitted: &AdmittedAttempt<'_, '_>,
        original: &MirFunction,
    ) -> Result<Self, ExecutionError> {
        let attempt = admitted.attempt();
        let block = |id: BasicBlockId| {
            attempt.work(1)?;
            let (actual, block) = original.blocks().nth(id.0).ok_or_else(mismatch)?;
            require(actual == id)?;
            Ok::<_, ExecutionError>(block)
        };
        let entry = block(original.entry())?;
        let [Statement::Let { local: state, .. }] = entry.statements() else {
            return Err(mismatch());
        };
        let Terminator::Goto { target: header } = entry.terminator() else {
            return Err(mismatch());
        };
        let Terminator::Branch {
            then_target: loop_body,
            else_target: exit,
            ..
        } = block(*header)?.terminator()
        else {
            return Err(mismatch());
        };
        require(loop_body != exit)?;
        let loop_body = block(*loop_body)?;
        let [Statement::Let { local: next, .. }] = loop_body.statements() else {
            return Err(mismatch());
        };
        let Terminator::Branch {
            then_target,
            else_target,
            ..
        } = loop_body.terminator()
        else {
            return Err(mismatch());
        };
        require(then_target != else_target)?;
        let Terminator::Goto { target: join } = block(*then_target)?.terminator() else {
            return Err(mismatch());
        };
        require(
            matches!(block(*else_target)?.terminator(), Terminator::Goto { target } if target == join),
        )?;
        let joined = block(*join)?;
        require(
            matches!(joined.statements(), [Statement::CopyFieldAssign { owner, .. }] if owner == state)
                && matches!(joined.terminator(), Terminator::Goto { target } if target == header),
        )?;
        require(state != next && join != header)?;
        Ok(Self {
            join: *join,
            header: *header,
            state: *state,
            next: *next,
            remaining: 3,
        })
    }
}

impl Frame {
    fn lookup(&self, id: LocalId) -> Option<usize> {
        self.locals
            .iter()
            .position(|slot| slot.is_some_and(|local| local.id == id))
    }

    fn available(&self, id: LocalId) -> Result<u64, ExecutionError> {
        self.lookup(id)
            .and_then(|index| self.locals[index])
            .and_then(|local| local.payload)
            .ok_or_else(mismatch)
    }
}

#[derive(Default)]
struct Geometry {
    bytes: u64,
    high_water: u64,
    frames: u64,
    frame_capacity: u64,
    tasks: u64,
    task_capacity: u64,
    values: [u64; 2],
    value_count: usize,
    value_capacity: usize,
}

impl Geometry {
    fn sub(&mut self, bytes: u64) -> Result<(), ExecutionError> {
        self.bytes = self.bytes.checked_sub(bytes).ok_or_else(mismatch)?;
        Ok(())
    }

    fn pop_task(&mut self) -> Result<(), ExecutionError> {
        self.tasks = self.tasks.checked_sub(1).ok_or_else(mismatch)?;
        Ok(())
    }

    fn take_value(&mut self) -> Result<u64, ExecutionError> {
        self.value_count = self.value_count.checked_sub(1).ok_or_else(mismatch)?;
        let payload = self.values[self.value_count];
        self.sub(payload)?;
        Ok(payload)
    }
}

struct Units {
    frame: u64,
    task: u64,
    value: u64,
    slot: u64,
    field: u64,
}

struct Oracle<'v, 'a, 's> {
    admitted: &'v AdmittedAttempt<'a, 's>,
    ordered: &'v OrderedNominal,
    rows: &'v [ComputeCut],
    units: Units,
    geometry: Geometry,
    cursor: usize,
    reach: usize,
    census: [usize; 4],
    next_activation: u32,
    through_third: bool,
    reached_boundary: bool,
}

impl<'a> Oracle<'_, 'a, '_> {
    fn check_cut(
        &mut self,
        owner: NominalOccurrence,
        kind: NextGate,
        site: CutSite,
        before: u64,
        prospective: u64,
    ) -> Result<(), ExecutionError> {
        self.admitted.attempt().work(1)?;
        let row = self.rows.get(self.cursor).ok_or_else(mismatch)?;
        require(
            (
                row.operation,
                row.occurrence,
                row.kind,
                row.site,
                row.before,
                row.prospective,
            ) == (
                owner.operation,
                owner.ordinal,
                kind,
                site,
                before,
                prospective,
            ),
        )?;
        self.cursor += 1;
        let dimension = match kind {
            NextGate::Fuel => 0,
            NextGate::CallDepth => 1,
            NextGate::ExpressionDepth => 2,
            NextGate::Storage => 3,
        };
        self.census[dimension] += 1;
        Ok(())
    }

    fn reserve(
        &mut self,
        owner: NominalOccurrence,
        site: CutSite,
        additional: u64,
    ) -> Result<u64, ExecutionError> {
        let before = self.geometry.bytes;
        let prospective = before.checked_add(additional).ok_or_else(mismatch)?;
        self.check_cut(owner, NextGate::Storage, site, before, prospective)?;
        self.geometry.high_water = self.geometry.high_water.max(prospective);
        Ok(prospective)
    }

    fn push_tasks(&mut self, owner: NominalOccurrence, count: usize) -> Result<(), ExecutionError> {
        for _ in 0..count {
            self.admitted.attempt().work(1)?;
            if self.geometry.tasks == self.geometry.task_capacity {
                require(self.geometry.task_capacity < 6)?;
                self.geometry.bytes = self.reserve(owner, CutSite::Queue, self.units.task)?;
                self.geometry.task_capacity += 1;
            }
            self.geometry.tasks += 1;
        }
        Ok(())
    }

    fn publish(
        &mut self,
        owner: NominalOccurrence,
        site: CutSite,
        payload: u64,
    ) -> Result<(), ExecutionError> {
        let index = self.geometry.value_count;
        require(index < self.geometry.values.len())?;
        let grows = index == self.geometry.value_capacity;
        let addition = payload
            .checked_add(if grows { self.units.value } else { 0 })
            .ok_or_else(mismatch)?;
        self.geometry.bytes = self.reserve(owner, site, addition)?;
        if grows {
            self.geometry.value_capacity += 1;
        }
        self.geometry.values[index] = payload;
        self.geometry.value_count += 1;
        Ok(())
    }

    fn take_scalar(&mut self) -> Result<(), ExecutionError> {
        require(self.geometry.take_value()? == 0)
    }

    fn reach(
        &mut self,
        location: Location,
        role: PlanRole,
        parent: Option<u32>,
        span: Span,
        expression: Option<&TypedExpr>,
    ) -> Result<NominalOccurrence, ExecutionError> {
        let attempt = self.admitted.attempt();
        attempt.work(1)?;
        let row = *self.ordered.rows.get(self.reach).ok_or_else(mismatch)?;
        require(
            row.ordinal as usize == self.reach
                && row.completed
                && row.function == location.function
                && row.activation == location.activation
                && row.block == location.block
                && row.statement == location.statement
                && row.role == role
                && row.lexical_parent == parent
                && row.origin == span
                && row.predecessor == row.ordinal.checked_sub(1),
        )?;
        let contract = self.admitted.contract();
        if let Some(site_index) = row.contract_site {
            let site = contract.sites().get(site_index).ok_or_else(mismatch)?;
            let contract_role = match role {
                PlanRole::Statement => Role::Statement,
                PlanRole::Terminator => Role::Terminator,
                PlanRole::Expression => Role::Expression,
                PlanRole::Entry => return Err(mismatch()),
            };
            require(
                (
                    site.function,
                    site.block,
                    site.statement,
                    site.origin,
                    site.ordinal,
                    site.role,
                ) == (
                    location.function,
                    location.block,
                    location.statement,
                    span,
                    site_index,
                    contract_role,
                ),
            )?;
            if let Some(expression) = expression {
                // The retained Contract stores exact original expression
                // pointers in addition to the coordinate carried by a site.
                let mut matched = false;
                for &(candidate, ordinal) in contract.expressions() {
                    attempt.work(1)?;
                    if ordinal == site_index {
                        require(!matched && std::ptr::eq(expression, candidate))?;
                        matched = true;
                    }
                }
                require(matched)?;
            }
        } else {
            require(role == PlanRole::Entry)?;
        }
        let before = u64::from(row.ordinal);
        self.check_cut(row, NextGate::Fuel, CutSite::Charge, before, before + 1)?;
        self.reach += 1;
        Ok(row)
    }

    fn expression(
        &mut self,
        location: Location,
        value: &'a TypedExpr,
        parent: NominalOccurrence,
        depth: u64,
        frame: &mut Frame,
    ) -> Result<(), ExecutionError> {
        // This checker covers only the admitted nominal compute path. Its
        // original MIR has no expression deeper than the frozen static bound.
        require((1..=4).contains(&depth))?;
        self.geometry.pop_task()?;
        let owner = self.reach(
            location,
            PlanRole::Expression,
            Some(parent.ordinal),
            value.span,
            Some(value),
        )?;
        self.check_cut(
            owner,
            NextGate::ExpressionDepth,
            CutSite::Depth,
            depth - 1,
            depth,
        )?;
        match &value.kind {
            ExprKind::Call {
                function,
                arguments,
            } if arguments.len() <= 1 => {
                // Invoke is enqueued before all argument Eval work.
                self.push_tasks(owner, 1 + arguments.len())?;
                for argument in arguments {
                    self.expression(location, argument, owner, depth + 1, frame)?;
                }
                self.geometry.pop_task()?;
                self.enter(*function, arguments.len(), Some(owner.ordinal))
            }
            ExprKind::RecordConstruct { fields, .. } if fields.len() == 2 => {
                self.push_tasks(owner, 1 + fields.len())?;
                for field in fields {
                    self.expression(location, &field.value, owner, depth + 1, frame)?;
                }
                self.geometry.pop_task()?;
                let payload = self.units.field.checked_mul(2).ok_or_else(mismatch)?;
                // The field-vector reservation is prospective. Its detached
                // bytes do not enter logical storage until publication.
                self.reserve(owner, CutSite::RecordFields, payload)?;
                self.take_scalar()?;
                self.take_scalar()?;
                self.publish(owner, CutSite::ValuePublication, payload)
            }
            ExprKind::Binary {
                op: BinaryOp::Subtract | BinaryOp::LessEqual,
                left,
                right,
            } => {
                // Push Binary, right, then left. The two operand values
                // leave the value buffer before the result reservation.
                self.push_tasks(owner, 3)?;
                self.expression(location, left, owner, depth + 1, frame)?;
                self.expression(location, right, owner, depth + 1, frame)?;
                self.geometry.pop_task()?;
                self.take_scalar()?;
                self.take_scalar()?;
                self.publish(owner, CutSite::ValuePublication, 0)
            }
            ExprKind::Local(local) => {
                let payload = frame.available(*local)?;
                if matches!(value.ty, ExprType::Record(_)) {
                    require(payload != 0)?;
                    self.reserve(owner, CutSite::MoveLookup, 0)?;
                    let index = frame.lookup(*local).ok_or_else(mismatch)?;
                    frame.locals[index].as_mut().ok_or_else(mismatch)?.payload = None;
                    self.geometry.sub(payload)?;
                } else {
                    require(payload == 0)?;
                }
                self.publish(owner, CutSite::ValuePublication, payload)
            }
            ExprKind::Parameter(parameter) => {
                require(frame.parameter == Some(*parameter))?;
                self.publish(owner, CutSite::ValuePublication, 0)
            }
            ExprKind::CopyFieldRead {
                owner: Place::Local(local),
                ..
            } => {
                require(frame.available(*local)? > 0)?;
                self.publish(owner, CutSite::ValuePublication, 0)
            }
            ExprKind::FormedRangeLiteral(_)
            | ExprKind::IntegerLiteral(_)
            | ExprKind::BoolLiteral(_) => self.publish(owner, CutSite::ValuePublication, 0),
            _ => Err(mismatch()),
        }
    }

    fn statement(
        &mut self,
        location: Location,
        row: &'a Statement,
        parent: NominalOccurrence,
        frame: &mut Frame,
    ) -> Result<(), ExecutionError> {
        self.geometry.pop_task()?;
        let (span, value) = match row {
            Statement::Let {
                span, initializer, ..
            } => (*span, initializer),
            Statement::CopyFieldAssign { span, value, .. } => (*span, value),
            _ => return Err(mismatch()),
        };
        let owner = self.reach(
            location,
            PlanRole::Statement,
            Some(parent.ordinal),
            span,
            None,
        )?;
        self.push_tasks(owner, 1)?; // Continuing Drive.
        let destination = if let Statement::Let { local, .. } = row {
            let existing = frame.lookup(*local);
            let addition = if existing.is_none() {
                self.units.slot
            } else {
                0
            };
            self.geometry.bytes = self.reserve(owner, CutSite::LocalLookup, addition)?;
            let index = existing.unwrap_or(frame.local_count);
            let slot = frame.locals.get_mut(index).ok_or_else(mismatch)?;
            if let Some(previous) = slot {
                // The recurring scalar is vacated after successful lookup.
                require(previous.payload == Some(0))?;
            } else {
                frame.local_count += 1;
            }
            *slot = Some(Local {
                id: *local,
                payload: None,
            });
            Some(index)
        } else {
            None
        };
        self.push_tasks(owner, 2)?; // Commit, then initializer/RHS Eval.
        self.expression(location, value, owner, 1, frame)?;
        self.geometry.pop_task()?;
        let payload = self.geometry.take_value()?;
        match (row, destination) {
            (Statement::Let { .. }, Some(index)) => {
                self.geometry.bytes = self.reserve(owner, CutSite::LocalPublication, payload)?;
                frame.locals[index].as_mut().ok_or_else(mismatch)?.payload = Some(payload);
            }
            (Statement::CopyFieldAssign { owner: local, .. }, None) => {
                require(payload == 0 && frame.available(*local)? > 0)?;
                self.reserve(owner, CutSite::FieldLookup, 0)?;
            }
            _ => return Err(mismatch()),
        }
        Ok(())
    }

    fn enter(
        &mut self,
        function: FunctionId,
        arguments: usize,
        parent: Option<u32>,
    ) -> Result<(), ExecutionError> {
        let attempt = self.admitted.attempt();
        let executable = self.admitted.contract().executable;
        let body = executable.function_with_work(function, || attempt.work(1))?;
        let mut boundary = if function == ROOT {
            Some(JoinedBackedge::from_original(self.admitted, body)?)
        } else {
            None
        };
        let declaration = executable
            .program
            .functions()
            .get(function.0)
            .and_then(|definition| definition.as_ordinary())
            .ok_or_else(mismatch)?;
        let frames = self.geometry.frames;
        require(
            frames < 2
                && body.cleanup.is_none()
                && body.temporaries.is_none()
                && declaration.parameters.len() == arguments
                && arguments <= 1
                && self.geometry.value_count >= arguments,
        )?;
        let activation = self.next_activation;
        self.next_activation = activation.checked_add(1).ok_or_else(mismatch)?;
        let mut location = Location {
            function,
            block: body.entry(),
            statement: usize::MAX,
            activation,
        };
        let entry = self.reach(location, PlanRole::Entry, parent, declaration.span, None)?;
        self.check_cut(
            entry,
            NextGate::CallDepth,
            CutSite::Depth,
            frames,
            frames + 1,
        )?;
        let grows = frames == self.geometry.frame_capacity;
        let parameters = self
            .units
            .slot
            .checked_mul(arguments as u64)
            .ok_or_else(mismatch)?;
        let reservation = parameters
            .checked_add(if grows { self.units.frame } else { 0 })
            .ok_or_else(mismatch)?;
        self.geometry.bytes = self.reserve(entry, CutSite::Frame, reservation)?;
        if grows {
            self.geometry.frame_capacity += 1;
        }
        self.geometry.frames += 1;
        for _ in 0..arguments {
            self.take_scalar()?;
        }
        let mut frame = Frame {
            parameter: declaration.parameters.first().copied(),
            locals: [None; 2],
            local_count: 0,
        };
        self.push_tasks(entry, 1)?;

        // Every edge consumes a new validated reach occurrence, so a cycle
        // cannot outlive the exact ordered input, even when the supplied cut
        // stream has a forged suffix.
        loop {
            attempt.work(1)?;
            let (_, block) = body.blocks().nth(location.block.0).ok_or_else(mismatch)?;
            for (statement, node) in block.statements().iter().enumerate() {
                location.statement = statement;
                self.statement(location, node, entry, &mut frame)?;
            }
            let terminator = block.terminator();
            if boundary.is_some() {
                require(!matches!(terminator, Terminator::Return { .. }))?;
            }
            location.statement = block.statements().len();
            self.geometry.pop_task()?;
            let origin =
                executable.origin_with_work(function, location.block, || attempt.work(1))?;
            let owner = self.reach(
                location,
                PlanRole::Terminator,
                Some(entry.ordinal),
                origin.span,
                None,
            )?;
            match terminator {
                Terminator::Goto { target } => {
                    require(owner.selected_successor == Some(*target))?;
                    let source = location.block;
                    location.block = *target;
                    self.push_tasks(owner, 1)?;
                    if let Some(pending) = &mut boundary {
                        if source == pending.join {
                            require(location.block == pending.header)?;
                            pending.remaining -= 1;
                            if pending.remaining == 0 {
                                let fields =
                                    self.units.field.checked_mul(2).ok_or_else(mismatch)?;
                                require(
                                    frame.parameter.is_none()
                                        && frame.local_count == 2
                                        && frame.available(pending.state)? == fields
                                        && frame.available(pending.next)? == 0
                                        && self.census == THIRD_BACKEDGE_CUTS
                                        && self.next_activation == 5
                                        && self.geometry.frames == 1
                                        && self.geometry.frame_capacity == 2
                                        && self.geometry.tasks == 1
                                        && self.geometry.task_capacity == 6
                                        && self.geometry.value_count == 0
                                        && self.geometry.value_capacity == 2
                                        && self.geometry.bytes == 1_264
                                        && self.geometry.high_water == 1_328,
                                )?;
                                // The Goto has queued the original header Drive.
                                // The bounded check stops here. The full walk
                                // continues from this same checked prefix.
                                self.reached_boundary = true;
                                if self.through_third {
                                    return Ok(());
                                }
                                boundary = None;
                            }
                        }
                    }
                }
                Terminator::Branch {
                    condition,
                    then_target,
                    else_target,
                } => {
                    // Select and condition Eval are pushed before the
                    // condition executes. Only a canonical successor is legal.
                    self.push_tasks(owner, 2)?;
                    self.expression(location, condition, owner, 1, &mut frame)?;
                    self.geometry.pop_task()?;
                    self.take_scalar()?;
                    let target = owner.selected_successor.ok_or_else(mismatch)?;
                    require(target == *then_target || target == *else_target)?;
                    location.block = target;
                    self.push_tasks(owner, 1)?;
                }
                Terminator::Return { value } => {
                    require(owner.selected_successor.is_none())?;
                    self.push_tasks(owner, 2)?;
                    self.expression(location, value, owner, 1, &mut frame)?;
                    self.geometry.pop_task()?;
                    let payload = self.geometry.take_value()?;
                    // Return reserves its own publication before frame
                    // retirement. The operand publication cannot provide it.
                    self.publish(owner, CutSite::ReturnPublication, payload)?;
                    let locals = self
                        .units
                        .slot
                        .checked_mul(frame.local_count as u64)
                        .ok_or_else(mismatch)?;
                    self.geometry
                        .sub(parameters.checked_add(locals).ok_or_else(mismatch)?)?;
                    for local in frame.locals.iter().flatten() {
                        self.geometry.sub(local.payload.unwrap_or(0))?;
                    }
                    self.geometry.frames =
                        self.geometry.frames.checked_sub(1).ok_or_else(mismatch)?;
                    return Ok(());
                }
                _ => return Err(mismatch()),
            }
        }
    }
}

pub(super) fn validate(
    admitted: &AdmittedAttempt<'_, '_>,
    ordered: &OrderedNominal,
    rows: &[ComputeCut],
) -> Result<(), ExecutionError> {
    validate_to(admitted, ordered, rows, false)
}

pub(super) fn validate_through_third(
    admitted: &AdmittedAttempt<'_, '_>,
    ordered: &OrderedNominal,
    rows: &[ComputeCut],
) -> Result<(), ExecutionError> {
    validate_to(admitted, ordered, rows, true)
}

fn validate_to(
    admitted: &AdmittedAttempt<'_, '_>,
    ordered: &OrderedNominal,
    rows: &[ComputeCut],
    through_third: bool,
) -> Result<(), ExecutionError> {
    let attempt = admitted.attempt();
    if attempt.root() != ROOT
        || ordered.root != ROOT
        || ordered.request_id != attempt.request_identity()
        || ordered.attempt_id != attempt.identity()
        || ordered.executable != admitted.contract().executable
    {
        return Err(ExecutionError::integrity("N1 foreign compute cut sequence"));
    }
    let check = || {
        attempt.work(1)?;
        let census = if through_third {
            THIRD_BACKEDGE_CUTS
        } else {
            CUTS
        };
        require(
            ordered.rows.len() == CUTS[0]
                && rows.len() == census.iter().sum()
                && admitted.contract().schema().fuel_unit() == 1,
        )?;
        let units = admitted.contract().schedule().machine;
        let units = Units {
            frame: u64::try_from(units[0]).map_err(|_| mismatch())?,
            task: u64::try_from(units[1]).map_err(|_| mismatch())?,
            value: u64::try_from(units[2]).map_err(|_| mismatch())?,
            slot: u64::try_from(units[3]).map_err(|_| mismatch())?,
            field: u64::try_from(units[5]).map_err(|_| mismatch())?,
        };
        let mut oracle = Oracle {
            admitted,
            ordered,
            rows,
            units,
            geometry: Geometry::default(),
            cursor: 0,
            reach: 0,
            census: [0; 4],
            next_activation: 0,
            through_third,
            reached_boundary: false,
        };
        oracle.enter(ROOT, 0, None)?;
        require(
            oracle.census == census
                && oracle.cursor == rows.len()
                && oracle.reach == census[0]
                && oracle.geometry.high_water == 1_328
                && oracle.reached_boundary,
        )?;
        if !through_third {
            let payload = oracle.units.field.checked_mul(2).ok_or_else(mismatch)?;
            require(
                oracle.next_activation == 66
                    && oracle.geometry.frames == 0
                    && oracle.geometry.frame_capacity == 2
                    && oracle.geometry.tasks == 0
                    && oracle.geometry.task_capacity == 6
                    && oracle.geometry.value_count == 1
                    && oracle.geometry.value_capacity == 2
                    && oracle.geometry.bytes == 1_136
                    && oracle.geometry.values[0] == payload,
            )?;
            // The outer interpreter releases the public result after the
            // final Return. This consumes the record without another cut.
            require(
                oracle.geometry.take_value()? == payload
                    && oracle.geometry.value_count == 0
                    && oracle.geometry.bytes == 1_088,
            )?;
        }
        Ok(())
    };
    check().map_err(|error| attempt.fail(error))
}
