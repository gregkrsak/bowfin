//! Source-bound trap path proof. The scheduler reproduces logical geometry;
//! the separate source walk binds that geometry to stopped evidence histories.

use super::super::ExecutionError;
use super::accounted_machine_next::NextGate;
use super::accounted_trap_cut_ledger::{TrapCutLedger, TrapCutSite};
use super::compute_join_budget::{Budget, Buffer};
use super::plan::{NativePlanV1, PlanFunction, PlanOperation, PlanRole};
use super::trap_plan_codec::Token::{self, Atom, Bool, Int, Key, List, Map, Null};
use crate::hir::{BinaryOp, ExprKind, ExprType, FieldId, FunctionId, LocalId, RecordId};
use crate::mir::{Statement, Terminator};

const OP_BOUND: usize = 18;
const CUT_BOUND: usize = 52;
const FRAME_BOUND: usize = 2;
const ACTIVATION_BOUND: usize = 3;
const TASK_BOUND: usize = 6;
const VALUE_BOUND: usize = 2;
const SITE_BOUND: usize = OP_BOUND * 2;
const ROOT: FunctionId = FunctionId(3);
type Result<T> = std::result::Result<T, ExecutionError>;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 trap plan source path proof")
}

fn require(condition: bool) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(invalid())
    }
}

fn integer(value: usize) -> Token {
    Int(value as i128)
}

fn count(value: usize) -> Result<u16> {
    u16::try_from(value).map_err(|_| invalid())
}

fn put_numbers(out: &mut Buffer<'_, Token>, values: &[usize]) -> Result<()> {
    out.push(List(count(values.len())?))?;
    for value in values {
        out.push(integer(*value))?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    Scalar(&'static str, i128),
    State([Option<i128>; 2]),
    Wide(&'static str, i128),
}

impl Value {
    fn number(self) -> Result<i128> {
        match self {
            Self::Scalar(_, number) => Ok(number),
            _ => Err(invalid()),
        }
    }

    fn payload(self) -> usize {
        usize::from(matches!(self, Self::State(_))) * 48
    }

    fn put(self, out: &mut Buffer<'_, Token>) -> Result<()> {
        match self {
            Self::Scalar(label, value) => {
                out.extend_from_slice(&[List(2), Atom(label), Int(value)])
            }
            Self::State(fields) => out.extend_from_slice(&[
                List(2),
                Atom("State"),
                List(2),
                fields[0].map_or(Null, Int),
                fields[1].map_or(Null, Int),
            ]),
            Self::Wide(label, value) => {
                out.extend_from_slice(&[List(3), Atom("WideSigned"), Atom(label), Int(value)])
            }
        }
    }

    fn put_kind(self, out: &mut Buffer<'_, Token>) -> Result<()> {
        match self {
            Self::Scalar(label, _) => out.push(Atom(label)),
            Self::State(_) => out.push(Atom("State")),
            Self::Wide(label, _) => {
                out.extend_from_slice(&[List(2), Atom("WideSigned"), Atom(label)])
            }
        }
    }

    fn put_selection(self, out: &mut Buffer<'_, Token>) -> Result<()> {
        match self {
            Self::State([Some(x), Some(left)]) => out.extend_from_slice(&[
                Map(2),
                Key("left"),
                List(2),
                Atom("Steps"),
                Int(left),
                Key("x"),
                List(2),
                Atom("Word"),
                Int(x),
            ]),
            _ => self.put(out),
        }
    }

    fn update(self, index: usize, value: Self) -> Result<Self> {
        let Self::State(mut fields) = self else {
            return Err(invalid());
        };
        *fields.get_mut(index).ok_or_else(invalid)? = Some(value.number()?);
        Ok(Self::State(fields))
    }
}

fn label(plan: &NativePlanV1<'_>, ty: ExprType) -> Result<&'static str> {
    match ty {
        ExprType::Range(id) => match plan.executable.program.range(id).name.as_str() {
            "Word" => Ok("Word"),
            "Steps" => Ok("Steps"),
            _ => Err(invalid()),
        },
        ExprType::Record(id) if plan.executable.program.record(id).name == "State" => Ok("State"),
        ExprType::IntegerLiteral => Ok("Raw"),
        _ => Err(invalid()),
    }
}

fn field(plan: &NativePlanV1<'_>, record: RecordId, field_id: FieldId) -> Result<usize> {
    let decl = plan.executable.program.record(record);
    require(decl.name == "State" && decl.fields.len() == 2)?;
    require(plan.executable.program.field(decl.fields[0]).name == "x")?;
    require(plan.executable.program.field(decl.fields[1]).name == "left")?;
    decl.fields
        .iter()
        .position(|found| *found == field_id)
        .ok_or_else(invalid)
}

fn function<'a>(plan: &'a NativePlanV1<'_>, id: FunctionId) -> Result<&'a PlanFunction> {
    plan.functions
        .iter()
        .find(|found| found.id == id)
        .ok_or_else(invalid)
}

fn operation<'a>(plan: &'a NativePlanV1<'_>, ordinal: usize) -> Result<&'a PlanOperation> {
    plan.operations.get(ordinal).ok_or_else(invalid)
}

fn source_op(
    plan: &NativePlanV1<'_>,
    id: FunctionId,
    role: PlanRole,
    position: usize,
) -> Result<usize> {
    plan.operations
        .iter()
        .position(|op| {
            op.function == id
                && op.role == role
                && (role == PlanRole::Entry || op.statement == position)
        })
        .ok_or_else(invalid)
}

fn statement<'a>(plan: &'a NativePlanV1<'_>, op: usize) -> Result<&'a Statement> {
    let source = operation(plan, op)?;
    function(plan, source.function)?
        .blocks
        .first()
        .ok_or_else(invalid)?
        .statements
        .get(source.statement)
        .ok_or_else(invalid)
}

fn children<'a>(plan: &'a NativePlanV1<'_>, op: usize) -> Result<&'a [usize]> {
    Ok(&operation(plan, op)?.children)
}

fn entry(plan: &NativePlanV1<'_>, id: FunctionId) -> Result<usize> {
    source_op(plan, id, PlanRole::Entry, 0)
}

fn ordinary<'a>(
    plan: &'a NativePlanV1<'_>,
    id: FunctionId,
) -> Result<&'a crate::hir::ValueFunction> {
    plan.executable
        .program
        .function(id)
        .as_ordinary()
        .ok_or_else(invalid)
}

fn parameter_count(plan: &NativePlanV1<'_>, id: FunctionId) -> Result<usize> {
    Ok(ordinary(plan, id)?.parameters.len())
}

fn checked_subtract(
    plan: &NativePlanV1<'_>,
    op: usize,
    left: Value,
    right: Value,
) -> Result<(&'static str, i128, bool)> {
    let expr = operation(plan, op)?
        .expression
        .as_ref()
        .ok_or_else(invalid)?;
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        ..
    } = expr.kind
    else {
        return Err(invalid());
    };
    let ExprType::Range(id) = expr.ty else {
        return Err(invalid());
    };
    let range = plan.executable.program.range(id);
    let math = left
        .number()?
        .checked_sub(right.number()?)
        .ok_or_else(invalid)?;
    Ok((
        label(plan, expr.ty)?,
        math,
        (i128::from(range.min)..=i128::from(range.max)).contains(&math),
    ))
}

#[derive(Clone, Copy)]
struct LogicalCut {
    work: usize,
    operation: usize,
    kind: NextGate,
    site: &'static str,
    before: usize,
    after: usize,
    lengths: [usize; 3],
    capacities: [usize; 3],
    place_capacities: [usize; FRAME_BOUND],
    storage: usize,
}

#[derive(Clone, Copy)]
enum TaskKind {
    Drive,
    Commit,
    Eval,
    Invoke,
    Record,
    Return,
    Binary,
}

impl TaskKind {
    fn label(self) -> &'static str {
        match self {
            Self::Drive => "Drive",
            Self::Commit => "Commit",
            Self::Eval => "Eval",
            Self::Invoke => "Invoke",
            Self::Record => "Record",
            Self::Return => "Return",
            Self::Binary => "Binary",
        }
    }
}

#[derive(Clone, Copy)]
struct Task {
    kind: TaskKind,
    operation: usize,
    work: usize,
    frame: usize,
    depth: usize,
}

impl Task {
    fn new(kind: TaskKind, operation: usize, work: usize, frame: usize) -> Self {
        Self {
            kind,
            operation,
            work,
            frame,
            depth: 0,
        }
    }

    fn eval(operation: usize, frame: usize, depth: usize) -> Self {
        Self {
            kind: TaskKind::Eval,
            operation,
            work: 0,
            frame,
            depth,
        }
    }
}

#[derive(Clone, Copy)]
struct Frame {
    function: FunctionId,
    statement: usize,
    parameter: Option<Value>,
    local: Option<(LocalId, Option<Value>)>,
}

impl Frame {
    fn places(self) -> usize {
        usize::from(self.parameter.is_some()) + usize::from(self.local.is_some())
    }

    fn payload(self) -> usize {
        self.parameter.map_or(0, Value::payload)
            + self
                .local
                .and_then(|(_, value)| value)
                .map_or(0, Value::payload)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Outcome {
    operation: usize,
    label: &'static str,
    value: i128,
}

struct Machine<'b, 'a, 'p> {
    plan: &'a NativePlanV1<'p>,
    ledger: &'a TrapCutLedger,
    cuts: Buffer<'b, LogicalCut>,
    enqueues: Buffer<'b, Token>,
    selections: Buffer<'b, Token>,
    enqueue_count: u16,
    selection_count: u16,
    frames: [Option<Frame>; ACTIVATION_BOUND],
    queue: [Option<Task>; TASK_BOUND],
    values: [Option<Value>; VALUE_BOUND],
    next_frame: usize,
    lengths: [usize; 3],
    capacities: [usize; 3],
    fuel: usize,
    peak: usize,
}

impl<'b, 'a, 'p> Machine<'b, 'a, 'p> {
    fn new(
        budget: &'b Budget<'_, '_, '_>,
        plan: &'a NativePlanV1<'p>,
        ledger: &'a TrapCutLedger,
    ) -> Result<Self> {
        let mut enqueues = budget.buffer(200)?;
        enqueues.push(List(0))?;
        let mut selections = budget.buffer(600)?;
        selections.push(List(0))?;
        Ok(Self {
            plan,
            ledger,
            cuts: budget.buffer(CUT_BOUND)?,
            enqueues,
            selections,
            enqueue_count: 0,
            selection_count: 0,
            frames: [None; ACTIVATION_BOUND],
            queue: [None; TASK_BOUND],
            values: [None; VALUE_BOUND],
            next_frame: 0,
            lengths: [0; 3],
            capacities: [0; 3],
            fuel: 0,
            peak: 0,
        })
    }

    fn storage(&self) -> usize {
        let [frames, tasks, values] = self.capacities;
        frames * 88
            + tasks * 136
            + values * 48
            + self
                .frames
                .iter()
                .flatten()
                .map(|frame| frame.places() * 64 + frame.payload())
                .sum::<usize>()
            + self
                .values
                .iter()
                .flatten()
                .map(|value| value.payload())
                .sum::<usize>()
    }

    fn cut(
        &mut self,
        task: Task,
        kind: NextGate,
        site: &'static str,
        before: usize,
        after: usize,
    ) -> Result<()> {
        let row = self.ledger.rows.get(self.cuts.len()).ok_or_else(invalid)?;
        require(
            row.ordinal as usize + 1 == task.work
                && row.operation as usize == task.operation
                && row.kind == kind
                && row.before as usize == before
                && row.prospective as usize == after
                && cut_label(row.site, kind) == site,
        )?;
        let mut place_capacities = [0; FRAME_BOUND];
        for (index, frame) in self.frames.iter().flatten().enumerate() {
            *place_capacities.get_mut(index).ok_or_else(invalid)? = frame.places();
        }
        self.cuts.push(LogicalCut {
            work: task.work,
            operation: task.operation,
            kind,
            site,
            before,
            after,
            lengths: self.lengths,
            capacities: self.capacities,
            place_capacities,
            storage: self.storage(),
        })
    }

    fn charge(&mut self, task: &mut Task) -> Result<()> {
        task.work = self.fuel + 1;
        self.cut(*task, NextGate::Fuel, "ChargeFuel", self.fuel, task.work)?;
        self.fuel = task.work;
        Ok(())
    }

    fn reserve(&mut self, task: Task, site: &'static str, delta: usize) -> Result<()> {
        let before = self.storage();
        let after = before.checked_add(delta).ok_or_else(invalid)?;
        self.cut(task, NextGate::Storage, site, before, after)?;
        self.peak = self.peak.max(after);
        Ok(())
    }

    fn push(&mut self, task: Task, by: Task, site: &'static str) -> Result<()> {
        let index = self.lengths[1];
        if index == self.capacities[1] {
            self.reserve(by, site, 136)?;
            self.capacities[1] += 1;
        }
        *self.queue.get_mut(index).ok_or_else(invalid)? = Some(task);
        self.lengths[1] += 1;
        self.enqueues.extend_from_slice(&[
            List(5),
            Atom(task.kind.label()),
            integer(task.operation),
            integer(task.frame),
            integer(task.depth),
            integer(by.operation),
        ])?;
        self.enqueue_count += 1;
        Ok(())
    }

    fn publish(&mut self, value: Value, task: Task, site: &'static str) -> Result<()> {
        let index = self.lengths[2];
        let grow = index == self.capacities[2];
        self.reserve(task, site, value.payload() + usize::from(grow) * 48)?;
        self.capacities[2] += usize::from(grow);
        *self.values.get_mut(index).ok_or_else(invalid)? = Some(value);
        self.lengths[2] += 1;
        Ok(())
    }

    fn pop_value(&mut self) -> Result<Value> {
        self.lengths[2] = self.lengths[2].checked_sub(1).ok_or_else(invalid)?;
        self.values[self.lengths[2]].take().ok_or_else(invalid)
    }

    fn enter(&mut self, function_id: FunctionId, arguments: usize) -> Result<()> {
        require(arguments <= 1 && parameter_count(self.plan, function_id)? == arguments)?;
        let frame_index = self.next_frame;
        let mut task = Task::new(
            TaskKind::Drive,
            entry(self.plan, function_id)?,
            0,
            frame_index,
        );
        self.charge(&mut task)?;
        let frames = self.lengths[0];
        self.cut(task, NextGate::CallDepth, "CallDepth", frames, frames + 1)?;
        let grow = frames == self.capacities[0];
        self.reserve(
            task,
            "ReserveFrame",
            usize::from(grow) * 88 + arguments * 64,
        )?;
        self.capacities[0] += usize::from(grow);
        let parameter = if arguments == 1 {
            Some(self.pop_value()?)
        } else {
            None
        };
        *self.frames.get_mut(frame_index).ok_or_else(invalid)? = Some(Frame {
            function: function_id,
            statement: 0,
            parameter,
            local: None,
        });
        self.lengths[0] += 1;
        self.next_frame += 1;
        let label = if frame_index == 0 {
            "RootDriveGrowth"
        } else {
            "CalleeDriveGrowth"
        };
        self.push(task, task, label)
    }

    fn selection(&mut self, task: Task) -> Result<()> {
        let span = operation(self.plan, task.operation)?.origin;
        self.selections.extend_from_slice(&[
            Map(7),
            Key("depth"),
            integer(task.depth),
            Key("frame"),
            integer(task.frame),
            Key("fuel"),
            integer(self.fuel),
            Key("kind"),
            Atom(task.kind.label()),
            Key("operation"),
            integer(task.operation),
            Key("origin"),
            List(2),
            integer(span.start),
            integer(span.end),
            Key("values"),
            List(count(self.lengths[2])?),
        ])?;
        for value in self.values.iter().flatten() {
            value.put_selection(&mut self.selections)?;
        }
        self.selection_count += 1;
        Ok(())
    }

    fn drive(&mut self, task: Task, mut frame: Frame) -> Result<()> {
        let block = function(self.plan, frame.function)?
            .blocks
            .first()
            .ok_or_else(invalid)?;
        if let Some(source) = block.statements.get(frame.statement) {
            let op = source_op(
                self.plan,
                frame.function,
                PlanRole::Statement,
                frame.statement,
            )?;
            let mut by = Task::new(TaskKind::Drive, op, 0, task.frame);
            self.charge(&mut by)?;
            frame.statement += 1;
            self.frames[task.frame] = Some(frame);
            self.push(by, by, "ContinueDriveGrowth")?;
            let (commit, rhs) = match source {
                Statement::Let { local, .. } => {
                    require(frame.local.is_none())?;
                    self.reserve(by, "ReserveLocal", 64)?;
                    frame.local = Some((*local, None));
                    self.frames[task.frame] = Some(frame);
                    ("LetCommitGrowth", "LetInitializerGrowth")
                }
                Statement::CopyFieldAssign { .. } => ("AssignCommitGrowth", "AssignRhsGrowth"),
                _ => return Err(invalid()),
            };
            self.push(
                Task::new(TaskKind::Commit, op, by.work, task.frame),
                by,
                commit,
            )?;
            let &[child] = children(self.plan, op)? else {
                return Err(invalid());
            };
            self.push(Task::eval(child, task.frame, 1), by, rhs)
        } else {
            require(matches!(block.terminator, Terminator::Return { .. }))?;
            let op = source_op(
                self.plan,
                frame.function,
                PlanRole::Terminator,
                frame.statement,
            )?;
            let mut by = Task::new(TaskKind::Return, op, 0, task.frame);
            self.charge(&mut by)?;
            self.push(by, by, "ReturnTaskGrowth")?;
            let &[child] = children(self.plan, op)? else {
                return Err(invalid());
            };
            self.push(Task::eval(child, task.frame, 1), by, "ReturnOperandGrowth")
        }
    }

    fn evaluate(&mut self, mut task: Task, frame: Frame) -> Result<()> {
        self.charge(&mut task)?;
        self.cut(
            task,
            NextGate::ExpressionDepth,
            "ExpressionDepth",
            task.depth - 1,
            task.depth,
        )?;
        let expr = operation(self.plan, task.operation)?
            .expression
            .as_ref()
            .ok_or_else(invalid)?;
        let children = children(self.plan, task.operation)?;
        let (kind, push_label, labels): (TaskKind, _, &[&'static str]) = match expr.kind {
            ExprKind::Call { .. } => (TaskKind::Invoke, "InvokeGrowth", &["CallArgumentGrowth"]),
            ExprKind::RecordConstruct { .. } => (
                TaskKind::Record,
                "RecordTaskGrowth",
                &["RecordFirstChildGrowth", "RecordSecondChildGrowth"],
            ),
            ExprKind::Binary {
                op: BinaryOp::Subtract,
                ..
            } => (
                TaskKind::Binary,
                "BinaryTaskGrowth",
                &["BinaryLeftGrowth", "BinaryRightGrowth"],
            ),
            ExprKind::Parameter(_)
            | ExprKind::IntegerLiteral(_)
            | ExprKind::FormedRangeLiteral(_) => {
                return self.publish(
                    scalar(self.plan, task.operation, frame.parameter)?,
                    task,
                    "ValuePublication",
                );
            }
            _ => return Err(invalid()),
        };
        require(children.len() <= labels.len())?;
        self.push(
            Task::new(kind, task.operation, task.work, task.frame),
            task,
            push_label,
        )?;
        for (child, site) in children.iter().zip(labels).rev() {
            self.push(Task::eval(*child, task.frame, task.depth + 1), task, site)?;
        }
        Ok(())
    }

    fn commit(&mut self, task: Task, mut frame: Frame) -> Result<()> {
        let value = self.pop_value()?;
        let (owner, before) = frame.local.ok_or_else(invalid)?;
        frame.local = Some(match statement(self.plan, task.operation)? {
            Statement::Let { local, .. } => {
                require(owner == *local && before.is_none())?;
                self.reserve(task, "LetPublication", value.payload())?;
                (owner, Some(value))
            }
            Statement::CopyFieldAssign {
                owner: local,
                record,
                field: field_id,
                ..
            } => {
                require(owner == *local)?;
                self.reserve(task, "LookupFieldOwner", 0)?;
                (
                    owner,
                    Some(
                        before
                            .ok_or_else(invalid)?
                            .update(field(self.plan, *record, *field_id)?, value)?,
                    ),
                )
            }
            _ => return Err(invalid()),
        });
        self.frames[task.frame] = Some(frame);
        Ok(())
    }

    fn run(&mut self, budget: &Budget<'_, '_, '_>) -> Result<Outcome> {
        self.enter(ROOT, 0)?;
        while self.lengths[1] > 0 {
            budget.work(1)?;
            self.lengths[1] -= 1;
            let task = self.queue[self.lengths[1]].take().ok_or_else(invalid)?;
            self.selection(task)?;
            let frame = self.frames[task.frame].ok_or_else(invalid)?;
            match task.kind {
                TaskKind::Drive => self.drive(task, frame)?,
                TaskKind::Eval => self.evaluate(task, frame)?,
                TaskKind::Commit => self.commit(task, frame)?,
                TaskKind::Invoke => {
                    let expr = operation(self.plan, task.operation)?
                        .expression
                        .as_ref()
                        .ok_or_else(invalid)?;
                    let ExprKind::Call {
                        function,
                        ref arguments,
                    } = expr.kind
                    else {
                        return Err(invalid());
                    };
                    self.enter(function, arguments.len())?;
                }
                TaskKind::Record => {
                    let expr = operation(self.plan, task.operation)?
                        .expression
                        .as_ref()
                        .ok_or_else(invalid)?;
                    let ExprKind::RecordConstruct { record, ref fields } = expr.kind else {
                        return Err(invalid());
                    };
                    require(fields.len() == 2)?;
                    self.reserve(task, "ReserveRecordFields", fields.len() * 24)?;
                    let mut value = Value::State([None; 2]);
                    for row in fields.iter().rev() {
                        value = value
                            .update(field(self.plan, record, row.field)?, self.pop_value()?)?;
                    }
                    self.publish(value, task, "RecordPublication")?;
                }
                TaskKind::Return => {
                    let value = self.pop_value()?;
                    self.publish(value, task, "ReturnPublication")?;
                    self.frames[task.frame] = None;
                    self.lengths[0] -= 1;
                }
                TaskKind::Binary => {
                    let right = self.pop_value()?;
                    let left = self.pop_value()?;
                    let (label, value, within) =
                        checked_subtract(self.plan, task.operation, left, right)?;
                    if within {
                        self.publish(Value::Scalar(label, value), task, "ValuePublication")?;
                    } else {
                        require(self.cuts.len() == self.ledger.rows.len())?;
                        self.enqueues.as_mut_slice()[0] = List(self.enqueue_count);
                        self.selections.as_mut_slice()[0] = List(self.selection_count);
                        return Ok(Outcome {
                            operation: task.operation,
                            label,
                            value,
                        });
                    }
                }
            }
        }
        Err(invalid())
    }
}

fn scalar(plan: &NativePlanV1<'_>, op: usize, parameter: Option<Value>) -> Result<Value> {
    let row = operation(plan, op)?;
    let expr = row.expression.as_ref().ok_or_else(invalid)?;
    match expr.kind {
        ExprKind::Parameter(id) => {
            require(ordinary(plan, row.function)?.parameters.as_slice() == [id])?;
            parameter.ok_or_else(invalid)
        }
        ExprKind::IntegerLiteral(number) => Ok(Value::Scalar("Raw", i128::from(number))),
        ExprKind::FormedRangeLiteral(number) => {
            let ExprType::Range(range) = expr.ty else {
                return Err(invalid());
            };
            let decl = plan.executable.program.range(range);
            require((decl.min..=decl.max).contains(&number))?;
            Ok(Value::Scalar(label(plan, expr.ty)?, i128::from(number)))
        }
        _ => Err(invalid()),
    }
}

fn cut_label(site: TrapCutSite, kind: NextGate) -> &'static str {
    match site {
        TrapCutSite::Fuel => "ChargeFuel",
        TrapCutSite::Depth if kind == NextGate::CallDepth => "CallDepth",
        TrapCutSite::Depth => "ExpressionDepth",
        TrapCutSite::ReserveFrame => "ReserveFrame",
        TrapCutSite::RootDriveGrowth => "RootDriveGrowth",
        TrapCutSite::ReserveLocal => "ReserveLocal",
        TrapCutSite::LetCommitGrowth => "LetCommitGrowth",
        TrapCutSite::LetOperandGrowth => "LetInitializerGrowth",
        TrapCutSite::ReturnOperandGrowth => "ReturnOperandGrowth",
        TrapCutSite::RecordRightGrowth => "RecordSecondChildGrowth",
        TrapCutSite::RecordLeftGrowth => "RecordFirstChildGrowth",
        TrapCutSite::ReserveRecordFields => "ReserveRecordFields",
        TrapCutSite::ValuePublication => "ValuePublication",
        TrapCutSite::RecordPublication => "RecordPublication",
        TrapCutSite::ReturnPublication => "ReturnPublication",
        TrapCutSite::LetPublication => "LetPublication",
        TrapCutSite::LookupFieldOwner => "LookupFieldOwner",
    }
}

#[derive(Clone, Copy)]
struct Site {
    kind: &'static str,
    owner: usize,
    label: &'static str,
}

fn site_key(operation: usize, part: usize) -> usize {
    operation * 2 + part
}

fn put_site(out: &mut Buffer<'_, Token>, site: usize) -> Result<()> {
    out.extend_from_slice(&[List(2), integer(site / 2), integer(site % 2)])
}

fn local_site(plan: &NativePlanV1<'_>, local: LocalId) -> Result<usize> {
    for (index, operation) in plan.operations.iter().enumerate() {
        if operation.role == PlanRole::Statement
            && matches!(statement(plan, index)?, Statement::Let { local: found, .. } if *found == local)
        {
            return Ok(site_key(index, 0));
        }
    }
    Err(invalid())
}

fn derive_sites(
    budget: &Budget<'_, '_, '_>,
    plan: &NativePlanV1<'_>,
) -> Result<[Option<Site>; SITE_BOUND]> {
    let mut result = [None; SITE_BOUND];
    let mut parents = [None; OP_BOUND];
    for (index, row) in plan.operations.iter().enumerate() {
        for child in &row.children {
            budget.work(1)?;
            require(
                parents
                    .get_mut(*child)
                    .ok_or_else(invalid)?
                    .replace(index)
                    .is_none(),
            )?;
        }
    }
    for (index, row) in plan.operations.iter().enumerate() {
        budget.work(1)?;
        let this = match row.role {
            PlanRole::Entry => match ordinary(plan, row.function)?.parameters.as_slice() {
                [] => continue,
                [id] => {
                    let decl = plan.executable.program.parameter(*id);
                    let crate::hir::ParameterType::Value(crate::hir::ValueType::Range(range)) =
                        decl.ty
                    else {
                        return Err(invalid());
                    };
                    Site {
                        kind: "Parameter",
                        owner: id.0,
                        label: label(plan, ExprType::Range(range))?,
                    }
                }
                _ => return Err(invalid()),
            },
            PlanRole::Statement => match statement(plan, index)? {
                Statement::Let {
                    local, initializer, ..
                } => Site {
                    kind: "Local",
                    owner: local.0,
                    label: label(plan, initializer.ty)?,
                },
                Statement::CopyFieldAssign { .. } => continue,
                _ => return Err(invalid()),
            },
            PlanRole::Terminator if row.function == ROOT => {
                let ty = ordinary(plan, ROOT)?.return_type.ok_or_else(invalid)?;
                Site {
                    kind: "ReturnDelivery",
                    owner: index,
                    label: label(plan, ty.into())?,
                }
            }
            PlanRole::Terminator => continue,
            PlanRole::Expression => {
                let expr = row.expression.as_ref().ok_or_else(invalid)?;
                let ty = label(plan, expr.ty)?;
                let parent = operation(plan, parents[index].ok_or_else(invalid)?)?;
                let kind = match &expr.kind {
                    ExprKind::RecordConstruct { .. } => "RecordBuild",
                    ExprKind::Call { .. } => "CallResult",
                    ExprKind::Binary {
                        op: BinaryOp::Subtract,
                        ..
                    } => {
                        result[site_key(index, 1)] = Some(Site {
                            kind: "TrapOperand",
                            owner: index,
                            label: ty,
                        });
                        "Expression"
                    }
                    _ if matches!(
                        parent.expression.as_ref().map(|expr| &expr.kind),
                        Some(ExprKind::Call { .. })
                    ) =>
                    {
                        "CallArgument"
                    }
                    _ => "Expression",
                };
                Site {
                    kind,
                    owner: index,
                    label: ty,
                }
            }
        };
        result[site_key(index, 0)] = Some(this);
    }
    Ok(result)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Work {
    id: usize,
    operation: usize,
    activation: usize,
    parent: usize,
}
impl Work {
    fn tokens(self) -> [Token; 4] {
        [
            integer(self.id),
            integer(self.operation),
            integer(self.activation),
            integer(self.parent),
        ]
    }
}

#[derive(Clone, Copy)]
struct Hold {
    activation: usize,
    caller: Work,
}
impl Hold {
    fn site(self) -> usize {
        site_key(self.caller.operation, 0)
    }

    fn put(self, out: &mut Buffer<'_, Token>) -> Result<()> {
        out.extend_from_slice(&[
            List(4),
            integer(self.activation),
            integer(self.caller.activation),
        ])?;
        put_site(out, self.site())?;
        out.push(integer(self.caller.id))
    }
}

#[derive(Clone, Copy)]
struct Active {
    id: usize,
    parent: usize,
    hold: Option<Hold>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Reserved,
    Partial,
    Available,
    Transferred,
    Vacant,
}
impl State {
    fn occupied(self) -> bool {
        matches!(self, Self::Reserved | Self::Partial | Self::Available)
    }

    fn label(self) -> &'static str {
        match self {
            Self::Reserved => "Reserved",
            Self::Partial => "Partial",
            Self::Available => "Available",
            Self::Transferred => "Transferred",
            Self::Vacant => "Vacant",
        }
    }
}

#[derive(Clone, Copy)]
struct Slot {
    activation: usize,
    generation: usize,
    state: State,
    mask: usize,
    value: Option<Value>,
    kind: Value,
    lifecycle: usize,
    outgoing: usize,
    creation: usize,
}

fn put_value(out: &mut Buffer<'_, Token>, value: Option<Value>) -> Result<()> {
    if let Some(value) = value {
        value.put(out)
    } else {
        out.push(Null)
    }
}

fn meter(kind: NextGate) -> usize {
    match kind {
        NextGate::Fuel => 1,
        NextGate::CallDepth => 2,
        NextGate::ExpressionDepth => 3,
        NextGate::Storage => 4,
    }
}

fn header(out: &mut Buffer<'_, Token>, kind: &'static str, work: Work, arity: u16) -> Result<()> {
    out.extend_from_slice(&[List(arity + 5), Atom(kind)])?;
    out.extend_from_slice(&work.tokens())
}

type Edges = [u64; SITE_BOUND];

fn add_edge(edges: &mut Edges, left: usize, right: usize) {
    let (left, right) = (left.min(right), left.max(right));
    edges[left] |= 1 << right;
}

fn put_edges(
    budget: &Budget<'_, '_, '_>,
    out: &mut Buffer<'_, Token>,
    edges: &Edges,
) -> Result<()> {
    let len = edges
        .iter()
        .map(|row| row.count_ones() as usize)
        .sum::<usize>();
    out.push(List(count(len)?))?;
    for (left, row) in edges.iter().enumerate() {
        budget.work(SITE_BOUND)?;
        for right in (left + 1)..SITE_BOUND {
            if row & (1 << right) != 0 {
                out.push(List(2))?;
                put_site(out, left)?;
                put_site(out, right)?;
            }
        }
    }
    Ok(())
}

struct Proof<'b, 'a, 'p, 'scope, 'attempt, 'request> {
    budget: &'b Budget<'scope, 'attempt, 'request>,
    plan: &'a NativePlanV1<'p>,
    cuts: &'a [LogicalCut],
    rows: Buffer<'b, Token>,
    stops: Buffer<'b, Token>,
    physical: Buffer<'b, Token>,
    depth_sites: Buffer<'b, Token>,
    row_count: usize,
    cut_count: usize,
    depth_count: usize,
    frontier_count: usize,
    held_row_count: usize,
    next_work: usize,
    next_activation: usize,
    open: [Option<Work>; OP_BOUND],
    open_count: usize,
    active: [Option<Active>; FRAME_BOUND],
    active_count: usize,
    entered: u64,
    cuts_maximum: [usize; 4],
    depths: [usize; 2],
    fuel: usize,
    storage_peak: usize,
    cursor: [usize; OP_BOUND + 1],
    occupied_max: usize,
    sites: [Option<Site>; SITE_BOUND],
    slots: [Option<Slot>; SITE_BOUND],
    edges: Edges,
}

impl<'b, 'a, 'p, 'scope, 'attempt, 'request> Proof<'b, 'a, 'p, 'scope, 'attempt, 'request> {
    fn new(
        budget: &'b Budget<'scope, 'attempt, 'request>,
        plan: &'a NativePlanV1<'p>,
        cuts: &'a [LogicalCut],
    ) -> Result<Self> {
        let mut rows = budget.buffer(3000)?;
        rows.push(List(0))?;
        let mut stops = budget.buffer(5200)?;
        stops.push(List(count(cuts.len())?))?;
        let mut physical = budget.buffer(145)?;
        physical.push(List(0))?;
        let mut depth_sites = budget.buffer(120)?;
        depth_sites.push(List(0))?;
        Ok(Self {
            budget,
            plan,
            cuts,
            rows,
            stops,
            physical,
            depth_sites,
            row_count: 0,
            cut_count: 0,
            depth_count: 0,
            frontier_count: 0,
            held_row_count: 0,
            next_work: 1,
            next_activation: 1,
            open: [None; OP_BOUND],
            open_count: 0,
            active: [None; FRAME_BOUND],
            active_count: 0,
            entered: 0,
            cuts_maximum: [1; 4],
            depths: [0; 2],
            fuel: 0,
            storage_peak: 0,
            cursor: [0; OP_BOUND + 1],
            occupied_max: 0,
            sites: derive_sites(budget, plan)?,
            slots: [None; SITE_BOUND],
            edges: [0; SITE_BOUND],
        })
    }

    fn frame(&self) -> Option<Active> {
        self.active.iter().flatten().next_back().copied()
    }

    fn event(&mut self, kind: &'static str, work: Work, arity: u16) -> Result<()> {
        let hold_event = matches!(kind, "Hold" | "ConvertHold" | "AbandonHold");
        let physical = if hold_event {
            self.held_row_count += 1;
            Null
        } else {
            *self.cursor.get_mut(work.id).ok_or_else(invalid)? += 1;
            integer(if self.entered & (1 << work.activation) != 0 {
                work.activation
            } else {
                self.frame().map_or(0, |frame| frame.id)
            })
        };
        self.event_at(kind, work, arity, physical)
    }

    fn event_at(
        &mut self,
        kind: &'static str,
        work: Work,
        arity: u16,
        physical: Token,
    ) -> Result<()> {
        if matches!(kind, "Enter" | "Leave") {
            *self.cursor.get_mut(work.id).ok_or_else(invalid)? += 1;
        }
        header(&mut self.rows, kind, work, arity)?;
        self.physical.push(physical)?;
        self.row_count += 1;
        Ok(())
    }

    fn start(&mut self, operation_index: usize, activation: usize) -> Result<Work> {
        let parent = self
            .open
            .iter()
            .flatten()
            .next_back()
            .map_or(0, |work| work.id);
        let work = Work {
            id: self.next_work,
            operation: operation_index,
            activation,
            parent,
        };
        *self.open.get_mut(self.open_count).ok_or_else(invalid)? = Some(work);
        self.open_count += 1;
        self.next_work += 1;
        self.cut(work, NextGate::Fuel, "ChargeFuel")?;
        self.event("Reached", work, 2)?;
        let operation = operation(self.plan, operation_index)?;
        self.rows.push(Atom(match operation.role {
            PlanRole::Entry => "Entry",
            PlanRole::Statement => "Statement",
            PlanRole::Terminator => "Terminator",
            PlanRole::Expression => "Expression",
        }))?;
        put_numbers(&mut self.rows, &operation.children)?;
        Ok(work)
    }

    fn finish(&mut self, work: Work) -> Result<()> {
        self.open_count = self.open_count.checked_sub(1).ok_or_else(invalid)?;
        require(self.open[self.open_count].take() == Some(work))?;
        self.event("Complete", work, 0)
    }

    fn suspend(&mut self, work: Work, child: usize, kind: &'static str) -> Result<()> {
        self.event("Suspend", work, 3)?;
        self.rows
            .extend_from_slice(&[integer(self.next_work), integer(child), Atom(kind)])
    }

    fn growth(&mut self, work: Work, labels: &[&'static str]) -> Result<()> {
        for label in labels {
            self.budget.work(1)?;
            if self.cuts.get(self.cut_count).is_some_and(|row| {
                (row.work, row.operation, row.kind, row.site)
                    == (work.id, work.operation, NextGate::Storage, *label)
            }) {
                self.cut(work, NextGate::Storage, label)?;
            }
        }
        Ok(())
    }

    fn cut(&mut self, work: Work, kind: NextGate, site: &'static str) -> Result<()> {
        let index = self.cut_count;
        let cut = *self.cuts.get(index).ok_or_else(invalid)?;
        require(
            (cut.work, cut.operation, cut.kind, cut.site) == (work.id, work.operation, kind, site),
        )?;
        let meter = meter(kind);
        if matches!(kind, NextGate::CallDepth | NextGate::ExpressionDepth) {
            let offset = if kind == NextGate::CallDepth { 84 } else { 92 };
            self.depth_sites.extend_from_slice(&[
                List(5),
                Int(0),
                integer(work.operation),
                integer(self.cursor[work.id]),
                integer(meter),
                integer(offset),
            ])?;
            self.depth_count += 1;
        }
        self.event("Cut", work, 13)?;
        self.cut_count += 1;
        let op = operation(self.plan, work.operation)?;
        self.rows.extend_from_slice(&[
            integer(index),
            integer(meter),
            Atom(site),
            integer(cut.before),
            integer(cut.after),
            integer(op.function.0),
            integer(op.origin.start),
            integer(op.origin.end),
        ])?;
        put_numbers(&mut self.rows, &cut.lengths)?;
        put_numbers(&mut self.rows, &cut.capacities)?;
        put_numbers(&mut self.rows, &cut.place_capacities[..cut.lengths[0]])?;
        self.rows.push(integer(cut.storage))?;
        self.shape(cut)?;
        self.stop(work, index, cut)?;
        match kind {
            NextGate::Fuel => self.fuel = cut.after,
            NextGate::CallDepth => self.depths[0] = self.depths[0].max(cut.after),
            NextGate::ExpressionDepth => self.depths[1] = self.depths[1].max(cut.after),
            NextGate::Storage => (),
        }
        Ok(())
    }

    fn shape(&mut self, cut: LogicalCut) -> Result<()> {
        fn component(
            out: &mut Buffer<'_, Token>,
            label: &'static str,
            fields: [usize; 5],
        ) -> Result<()> {
            out.push(List(6))?;
            out.push(Atom(label))?;
            for field in fields {
                out.push(integer(field))?;
            }
            Ok(())
        }

        let [frames, tasks, values] = cut.lengths;
        let [frame_cap, task_cap, value_cap] = cut.capacities;
        let out = &mut self.rows;
        if cut.kind != NextGate::Storage {
            return out.push(List(0));
        }
        let delta = cut.after.checked_sub(cut.before).ok_or_else(invalid)?;
        match cut.site {
            "ReserveFrame" => {
                let slots =
                    parameter_count(self.plan, operation(self.plan, cut.operation)?.function)?;
                let grows = usize::from(frames == frame_cap);
                require(delta == grows * 88 + slots * 64)?;
                out.push(List(2))?;
                component(
                    out,
                    "Frames",
                    [frames, frame_cap, frames + 1, frame_cap + grows, 88],
                )?;
                component(out, "FrameSlots", [0, 0, slots, slots, 64])
            }
            "ReserveLocal" => {
                require(delta == 64)?;
                let last = *cut
                    .place_capacities
                    .get(frames.checked_sub(1).ok_or_else(invalid)?)
                    .ok_or_else(invalid)?;
                out.push(List(1))?;
                component(out, "FrameSlots", [last, last, last + 1, last + 1, 64])
            }
            "ReserveRecordFields" | "LetPublication" => {
                require(delta == 48)?;
                let name = if cut.site == "LetPublication" {
                    "InitializedLocalRecordFields"
                } else {
                    "PublicRecordFields"
                };
                out.push(List(1))?;
                component(out, name, [0, 0, 2, 2, 24])
            }
            "ValuePublication" | "RecordPublication" | "ReturnPublication" => {
                let grows = usize::from(values == value_cap);
                let payload = delta.checked_sub(grows * 48).ok_or_else(invalid)?;
                require(matches!(payload, 0 | 48))?;
                out.push(List(if payload == 0 { 1 } else { 2 }))?;
                component(
                    out,
                    "Values",
                    [values, value_cap, values + 1, value_cap + grows, 48],
                )?;
                if payload != 0 {
                    component(out, "PublicRecordFields", [0, 0, 2, 2, 24])?;
                }
                Ok(())
            }
            "LookupFieldOwner" => {
                require(delta == 0)?;
                out.push(List(0))
            }
            site if site.ends_with("Growth") => {
                require(tasks == task_cap && delta == 136)?;
                out.push(List(1))?;
                component(
                    out,
                    "Tasks",
                    [tasks, task_cap, tasks + 1, task_cap + 1, 136],
                )
            }
            _ => Err(invalid()),
        }
    }

    fn stop(&mut self, work: Work, index: usize, cut: LogicalCut) -> Result<()> {
        let meter = meter(cut.kind);
        let bound = &mut self.cuts_maximum[meter - 1];
        let reachable = cut.after > *bound;
        *bound = (*bound).max(cut.after);
        let threshold = (cut.after as i128) - 1;
        self.budget.work(index)?;
        let blocker = self.cuts[..index]
            .iter()
            .position(|prior| prior.kind == cut.kind && (prior.after as i128) > threshold);
        require(reachable == (threshold >= 1 && blocker.is_none()))?;
        self.frontier_count += usize::from(reachable);
        if cut.kind == NextGate::Storage {
            self.storage_peak = self.storage_peak.max(cut.after);
        }
        let occupied = self
            .slots
            .iter()
            .flatten()
            .filter(|slot| slot.state.occupied())
            .count();
        let holds = self
            .active
            .iter()
            .flatten()
            .filter(|frame| frame.hold.is_some())
            .count();
        let out = &mut self.stops;
        out.extend_from_slice(&[
            List(9),
            integer(index),
            integer(self.row_count - 1),
            Int(threshold),
            Bool(reachable),
            blocker.map_or(Int(-1), integer),
            List(count(self.open_count)?),
        ])?;
        for owner in self.open.iter().flatten().rev() {
            out.push(List(4))?;
            out.extend_from_slice(&owner.tokens())?;
        }
        out.push(List(count(holds)?))?;
        for frame in self.active.iter().flatten().rev() {
            if let Some(hold) = frame.hold {
                hold.put(out)?;
            }
        }
        out.push(List(count(occupied)?))?;
        self.budget.work(SITE_BOUND)?;
        for (site, slot) in self.slots.iter().enumerate() {
            if let Some(slot) = slot.filter(|slot| slot.state.occupied()) {
                out.push(List(2))?;
                put_site(out, site)?;
                out.extend_from_slice(&[
                    List(5),
                    integer(slot.activation),
                    integer(slot.generation),
                    Atom(slot.state.label()),
                    integer(slot.mask),
                ])?;
                put_value(out, slot.value)?;
            }
        }
        out.push(List(count(2 + self.active_count + holds)?))?;
        header(out, "LimitStop", work, 5)?;
        out.extend_from_slice(&[
            integer(meter),
            Atom(cut.site),
            integer(index),
            integer(cut.before),
            integer(cut.after),
        ])?;
        for frame in self.active.iter().flatten().rev() {
            self.budget.work(self.open_count)?;
            let ancestor = ancestor(&self.open[..self.open_count - 1], frame.id);
            header(out, "Leave", work, 4)?;
            out.extend_from_slice(&[
                integer(frame.id),
                integer(frame.parent),
                Atom("Limit"),
                ancestor,
            ])?;
            if let Some(hold) = frame.hold {
                header(out, "AbandonHold", work, 1)?;
                hold.put(out)?;
            }
        }
        header(out, "Terminal", work, 5)?;
        out.extend_from_slice(&[
            Atom("Limit"),
            integer(self.fuel),
            integer(self.storage_peak),
            integer(self.depths[0]),
            integer(self.depths[1]),
        ])
    }

    fn collision(&mut self, site: usize) -> Result<()> {
        require(self.sites.get(site).is_some_and(Option::is_some))?;
        self.budget.work(SITE_BOUND + FRAME_BOUND)?;
        let mut occupied = 0;
        for (other, slot) in self.slots.iter().enumerate() {
            if slot.is_some_and(|slot| slot.state.occupied()) {
                require(other != site)?;
                add_edge(&mut self.edges, site, other);
                occupied += 1;
            }
        }
        for frame in self.active.iter().flatten() {
            if let Some(hold) = frame.hold {
                let other = hold.site();
                require(other != site)?;
                add_edge(&mut self.edges, site, other);
                occupied += 1;
            }
        }
        self.occupied_max = self.occupied_max.max(occupied + 1);
        Ok(())
    }

    fn slot(&self, site: usize, states: &[State]) -> Result<Slot> {
        let slot = self
            .slots
            .get(site)
            .copied()
            .flatten()
            .ok_or_else(invalid)?;
        require(states.contains(&slot.state))?;
        Ok(slot)
    }

    fn reserve(&mut self, work: Work, site: usize, activation: usize, kind: Value) -> Result<Slot> {
        self.collision(site)?;
        let generation = self.slots[site].map_or(1, |slot| {
            if slot.activation == activation {
                slot.generation + 1
            } else {
                1
            }
        });
        let slot = Slot {
            activation,
            generation,
            state: State::Reserved,
            mask: 0,
            value: None,
            kind,
            lifecycle: 1,
            outgoing: 0,
            creation: self.row_count,
        };
        self.slots[site] = Some(slot);
        self.event("Reserve", work, 4)?;
        put_site(&mut self.rows, site)?;
        self.rows
            .extend_from_slice(&[integer(activation), integer(generation)])?;
        kind.put_kind(&mut self.rows)?;
        Ok(slot)
    }

    fn available(&mut self, work: Work, site: usize, value: Value) -> Result<()> {
        let mut slot = self.slot(site, &[State::Reserved, State::Partial])?;
        slot.state = State::Available;
        slot.value = Some(value);
        slot.lifecycle += 1;
        self.slots[site] = Some(slot);
        self.event("Available", work, 5)?;
        put_site(&mut self.rows, site)?;
        self.rows.extend_from_slice(&[
            integer(slot.activation),
            integer(slot.generation),
            integer(slot.mask),
        ])?;
        value.put(&mut self.rows)
    }

    fn vacate(&mut self, work: Work, site: usize) -> Result<()> {
        let mut slot = self.slot(site, &[State::Available])?;
        slot.state = State::Vacant;
        slot.value = None;
        slot.lifecycle += 1;
        self.slots[site] = Some(slot);
        self.event("Vacate", work, 3)?;
        put_site(&mut self.rows, site)?;
        self.rows
            .extend_from_slice(&[integer(slot.activation), integer(slot.generation)])
    }

    fn transfer(
        &mut self,
        work: Work,
        source: usize,
        destination: usize,
        activation: usize,
        value: Value,
        moves: bool,
    ) -> Result<()> {
        let mut from = self.slot(source, &[State::Available])?;
        require(from.value == Some(value))?;
        let mut to = self.reserve(work, destination, activation, value)?;
        to.state = State::Available;
        to.mask = from.mask;
        to.value = Some(value);
        to.lifecycle += 1;
        from.lifecycle += 1;
        from.outgoing += 1;
        if moves {
            from.state = State::Transferred;
        }
        require(from.lifecycle <= 5 && from.outgoing <= 2)?;
        self.slots[source] = Some(from);
        self.slots[destination] = Some(to);
        self.event(if moves { "Move" } else { "Copy" }, work, 8)?;
        put_site(&mut self.rows, source)?;
        put_site(&mut self.rows, destination)?;
        self.rows.extend_from_slice(&[
            integer(from.activation),
            integer(from.generation),
            integer(to.activation),
            integer(to.generation),
            integer(from.mask),
        ])?;
        value.put(&mut self.rows)
    }

    fn field(
        &mut self,
        work: Work,
        owner: usize,
        source: usize,
        index: usize,
        build: bool,
    ) -> Result<Value> {
        let permitted: &[State] = if build {
            &[State::Reserved, State::Partial]
        } else {
            &[State::Available]
        };
        let mut parent = self.slot(owner, permitted)?;
        let value = self
            .slot(source, &[State::Available])?
            .value
            .ok_or_else(invalid)?;
        let result = parent
            .value
            .unwrap_or(Value::State([None; 2]))
            .update(index, value)?;
        let old = parent.mask;
        parent.mask |= 1 << index;
        parent.value = Some(result);
        if build {
            parent.state = State::Partial;
            parent.lifecycle += 1;
        }
        self.slots[owner] = Some(parent);
        self.event(if build { "Partial" } else { "Mutation" }, work, 8)?;
        put_site(&mut self.rows, owner)?;
        self.rows.extend_from_slice(&[
            integer(parent.activation),
            integer(parent.generation),
            integer(old),
            integer(parent.mask),
        ])?;
        put_site(&mut self.rows, source)?;
        self.rows.push(integer(index))?;
        result.put(&mut self.rows)?;
        self.vacate(work, source)?;
        Ok(result)
    }

    fn expression(
        &mut self,
        index: usize,
        activation: usize,
        parameter: Option<Value>,
    ) -> PathResult<Value> {
        self.budget.work(1)?;
        let work = self.start(index, activation)?;
        self.cut(work, NextGate::ExpressionDepth, "ExpressionDepth")?;
        let site = site_key(index, 0);
        let expr = operation(self.plan, index)?
            .expression
            .as_ref()
            .ok_or_else(invalid)?;
        let children = children(self.plan, index)?;
        let value = match &expr.kind {
            ExprKind::Call {
                function,
                arguments,
            } => {
                self.growth(work, &["CallArgumentGrowth"])?;
                require(arguments.len() == children.len() && arguments.len() <= 1)?;
                let argument = if let [child] = children {
                    self.suspend(work, *child, "Argument")?;
                    Some((*child, self.expression(*child, activation, parameter)?))
                } else {
                    None
                };
                self.suspend(work, entry(self.plan, *function)?, "Call")?;
                let value = self.function_path(*function, argument, Some(work))?;
                self.finish(work)?;
                return Ok(value);
            }
            ExprKind::RecordConstruct { record, fields } => {
                self.growth(work, &["RecordSecondChildGrowth", "RecordFirstChildGrowth"])?;
                require(fields.len() == 2 && fields.len() == children.len())?;
                let mut value = Value::State([None; 2]);
                for (source, child) in fields.iter().zip(children) {
                    self.suspend(work, *child, "ConstructorField")?;
                    value = value.update(
                        field(self.plan, *record, source.field)?,
                        self.expression(*child, activation, parameter)?,
                    )?;
                }
                self.cut(work, NextGate::Storage, "ReserveRecordFields")?;
                self.reserve(work, site, activation, value)?;
                for (source, child) in fields.iter().zip(children) {
                    self.field(
                        work,
                        site,
                        site_key(*child, 0),
                        field(self.plan, *record, source.field)?,
                        true,
                    )?;
                }
                self.cut(work, NextGate::Storage, "RecordPublication")?;
                self.available(work, site, value)?;
                self.finish(work)?;
                return Ok(value);
            }
            ExprKind::Binary {
                op: BinaryOp::Subtract,
                ..
            } => {
                self.growth(work, &["BinaryRightGrowth", "BinaryLeftGrowth"])?;
                let &[left, right] = children else {
                    return Err(invalid().into());
                };
                self.suspend(work, left, "BinaryLeft")?;
                let a = self.expression(left, activation, parameter)?;
                self.suspend(work, right, "BinaryRight")?;
                let b = self.expression(right, activation, parameter)?;
                let (label, value, within) = checked_subtract(self.plan, index, a, b)?;
                if !within {
                    self.range_trap(work, left, right, label, value)?;
                    return Err(PathFailure::Trapped(Outcome {
                        operation: index,
                        label,
                        value,
                    }));
                }
                self.vacate(work, site_key(right, 0))?;
                self.vacate(work, site_key(left, 0))?;
                Value::Scalar(label, value)
            }
            _ => scalar(self.plan, index, parameter)?,
        };
        self.cut(work, NextGate::Storage, "ValuePublication")?;
        if matches!(expr.kind, ExprKind::Parameter(_)) {
            let source = entry(self.plan, operation(self.plan, index)?.function)?;
            self.transfer(work, site_key(source, 0), site, activation, value, false)?;
        } else {
            self.reserve(work, site, activation, value)?;
            self.available(work, site, value)?;
        }
        self.finish(work)?;
        Ok(value)
    }

    fn function_path(
        &mut self,
        id: FunctionId,
        argument: Option<(usize, Value)>,
        caller: Option<Work>,
    ) -> PathResult<Value> {
        self.budget.work(1)?;
        let activation = self.next_activation;
        self.next_activation += 1;
        let parent = caller.map_or(0, |work| work.activation);
        require(parameter_count(self.plan, id)? == usize::from(argument.is_some()))?;
        let entry = entry(self.plan, id)?;
        let work = self.start(entry, activation)?;
        self.cut(work, NextGate::CallDepth, "CallDepth")?;
        self.cut(work, NextGate::Storage, "ReserveFrame")?;
        *self.active.get_mut(self.active_count).ok_or_else(invalid)? = Some(Active {
            id: activation,
            parent,
            hold: None,
        });
        self.active_count += 1;
        self.entered |= 1 << activation;
        self.event_at("Enter", work, 4, integer(parent))?;
        self.rows.extend_from_slice(&[
            integer(activation),
            integer(parent),
            caller.map_or(Int(-1), |work| integer(work.operation)),
            integer(usize::from(argument.is_some())),
        ])?;
        if let Some(caller) = caller {
            let hold = Hold { activation, caller };
            self.collision(hold.site())?;
            self.active[self.active_count - 1]
                .as_mut()
                .ok_or_else(invalid)?
                .hold = Some(hold);
            self.event("Hold", work, 1)?;
            hold.put(&mut self.rows)?;
        }
        if let Some((source, value)) = argument {
            self.transfer(
                work,
                site_key(source, 0),
                site_key(entry, 0),
                activation,
                value,
                false,
            )?;
            self.vacate(work, site_key(source, 0))?;
        }
        self.growth(
            work,
            &[if caller.is_some() {
                "CalleeDriveGrowth"
            } else {
                "RootDriveGrowth"
            }],
        )?;
        let function = function(self.plan, id)?;
        let [block] = function.blocks.as_slice() else {
            return Err(invalid().into());
        };
        let parameter = argument.map(|(_, value)| value);
        let mut local = None;
        for (position, stmt) in block.statements.iter().enumerate() {
            let index = source_op(self.plan, id, PlanRole::Statement, position)?;
            let owner = self.start(index, activation)?;
            let &[child] = children(self.plan, index)? else {
                return Err(invalid().into());
            };
            self.growth(owner, &["ContinueDriveGrowth"])?;
            match stmt {
                Statement::Let { .. } => {
                    self.cut(owner, NextGate::Storage, "ReserveLocal")?;
                    self.growth(owner, &["LetCommitGrowth", "LetInitializerGrowth"])?;
                    self.suspend(owner, child, "Initializer")?;
                    let value = self.expression(child, activation, parameter)?;
                    self.cut(owner, NextGate::Storage, "LetPublication")?;
                    require(matches!(value, Value::State(_)))?;
                    self.transfer(
                        owner,
                        site_key(child, 0),
                        site_key(index, 0),
                        activation,
                        value,
                        true,
                    )?;
                    require(local.replace(site_key(index, 0)).is_none())?;
                }
                Statement::CopyFieldAssign {
                    owner: binding,
                    record,
                    field: field_id,
                    ..
                } => {
                    self.growth(owner, &["AssignCommitGrowth", "AssignRhsGrowth"])?;
                    self.suspend(owner, child, "AssignmentRhs")?;
                    self.expression(child, activation, parameter)?;
                    self.cut(owner, NextGate::Storage, "LookupFieldOwner")?;
                    self.budget.work(self.plan.operations.len())?;
                    self.field(
                        owner,
                        local_site(self.plan, *binding)?,
                        site_key(child, 0),
                        field(self.plan, *record, *field_id)?,
                        false,
                    )?;
                }
                _ => return Err(invalid().into()),
            }
            self.finish(owner)?;
        }
        require(matches!(block.terminator, Terminator::Return { .. }))?;
        let ret = source_op(self.plan, id, PlanRole::Terminator, block.statements.len())?;
        let owner = self.start(ret, activation)?;
        let &[operand] = children(self.plan, ret)? else {
            return Err(invalid().into());
        };
        self.growth(owner, &["ReturnOperandGrowth"])?;
        self.suspend(owner, operand, "ReturnOperand")?;
        let value = self.expression(operand, activation, parameter)?;
        self.cut(owner, NextGate::Storage, "ReturnPublication")?;
        if caller.is_some() {
            let hold = self.active[self.active_count - 1]
                .as_mut()
                .ok_or_else(invalid)?
                .hold
                .take()
                .ok_or_else(invalid)?;
            self.event("ConvertHold", owner, 1)?;
            hold.put(&mut self.rows)?;
        }
        let dst = site_key(caller.map_or(ret, |work| work.operation), 0);
        let moves = matches!(value, Value::State(_));
        self.transfer(
            owner,
            site_key(operand, 0),
            dst,
            caller.map_or(activation, |work| work.activation),
            value,
            moves,
        )?;
        if !moves {
            self.vacate(owner, site_key(operand, 0))?;
        }
        if parameter.is_some() {
            self.vacate(owner, site_key(entry, 0))?;
        }
        if let Some(local) = local {
            self.vacate(owner, local)?;
        }
        self.event_at("Leave", owner, 5, integer(parent))?;
        self.rows.extend_from_slice(&[
            integer(activation),
            integer(parent),
            Atom("Return"),
            caller.map_or(Int(-1), |work| integer(work.operation)),
        ])?;
        put_site(&mut self.rows, dst)?;
        let frame = self.pop_active()?;
        require(frame.id == activation && frame.parent == parent && frame.hold.is_none())?;
        require(caller.is_some())?;
        self.finish(owner)?;
        self.finish(work)?;
        Ok(value)
    }

    fn pop_active(&mut self) -> Result<Active> {
        self.active_count = self.active_count.checked_sub(1).ok_or_else(invalid)?;
        self.active[self.active_count].take().ok_or_else(invalid)
    }

    fn range_trap(
        &mut self,
        work: Work,
        left: usize,
        right: usize,
        label: &'static str,
        math: i128,
    ) -> Result<()> {
        let site = site_key(work.operation, 1);
        let value = Value::Wide(label, math);
        self.reserve(work, site, work.activation, value)?;
        self.available(work, site, value)?;
        self.vacate(work, site_key(right, 0))?;
        self.vacate(work, site_key(left, 0))?;
        self.event("RangeTrap", work, 3)?;
        put_site(&mut self.rows, site)?;
        self.rows.extend_from_slice(&[Atom(label), Int(math)])?;
        while self.active_count > 0 {
            let frame = self.pop_active()?;
            self.budget.work(self.open_count)?;
            let ancestor = ancestor(&self.open[..self.open_count - 1], frame.id);
            self.event_at("Leave", work, 4, integer(frame.parent))?;
            self.rows.extend_from_slice(&[
                integer(frame.id),
                integer(frame.parent),
                Atom("Trap"),
                ancestor,
            ])?;
            if let Some(hold) = frame.hold {
                self.event("AbandonHold", work, 1)?;
                hold.put(&mut self.rows)?;
            }
        }
        self.event("Terminal", work, 5)?;
        self.rows.extend_from_slice(&[
            Atom("Trap"),
            integer(self.fuel),
            integer(self.storage_peak),
            integer(self.depths[0]),
            integer(self.depths[1]),
        ])
    }

    fn analyze(&mut self) -> Result<Outcome> {
        let outcome = match self.function_path(ROOT, None, None) {
            Err(PathFailure::Trapped(outcome)) => outcome,
            Err(PathFailure::Engineering(error)) => return Err(error),
            Ok(_) => return Err(invalid()),
        };
        require(self.cut_count == self.cuts.len() && self.active_count == 0)?;
        self.rows.as_mut_slice()[0] = List(count(self.row_count)?);
        self.physical.as_mut_slice()[0] = List(count(self.row_count)?);
        self.depth_sites.as_mut_slice()[0] = List(count(self.depth_count)?);
        Ok(outcome)
    }
}

fn ancestor(open: &[Option<Work>], activation: usize) -> Token {
    open.iter()
        .flatten()
        .rev()
        .find(|work| work.activation == activation)
        .map_or(Int(-1), |work| integer(work.operation))
}

enum PathFailure {
    Trapped(Outcome),
    Engineering(ExecutionError),
}
impl From<ExecutionError> for PathFailure {
    fn from(error: ExecutionError) -> Self {
        Self::Engineering(error)
    }
}

type PathResult<T> = std::result::Result<T, PathFailure>;

fn conditional(
    budget: &Budget<'_, '_, '_>,
    out: &mut Buffer<'_, Token>,
    proof: &Proof<'_, '_, '_, '_, '_, '_>,
    outcome: Outcome,
) -> Result<Edges> {
    let pick = |kind| {
        proof
            .sites
            .iter()
            .position(|site| site.is_some_and(|site| site.kind == kind))
            .ok_or_else(invalid)
    };
    let result = site_key(outcome.operation, 0);
    let delivery = pick("ReturnDelivery")?;
    let parameter = pick("Parameter")?;
    let local = pick("Local")?;
    let called_function = operation(proof.plan, outcome.operation)?.function;
    let held = proof.plan.operations.iter().position(|row| {
        matches!(row.expression.as_ref().map(|expr| &expr.kind), Some(ExprKind::Call { function, .. }) if *function == called_function)
    }).ok_or_else(invalid)?;
    let held = site_key(held, 0);
    let &[left, right] = children(proof.plan, outcome.operation)? else {
        return Err(invalid());
    };
    let mut edges = [0; SITE_BOUND];
    budget.work(SITE_BOUND * 4)?;
    for group in [
        &[result, held, parameter, local][..],
        &[delivery, held, local][..],
    ] {
        for (index, left) in group.iter().enumerate() {
            for right in &group[index + 1..] {
                add_edge(&mut edges, *left, *right);
            }
        }
    }
    out.extend_from_slice(&[
        Map(3),
        Key("guards"),
        List(1),
        List(3),
        Atom("InRange"),
        integer(outcome.operation),
        Atom(outcome.label),
        Key("reachability"),
        Atom("ExcludedForExactFixture"),
        Key("tail"),
        List(6),
        List(2),
        Atom("VacateOperands"),
        List(2),
        integer(right),
        integer(left),
        List(3),
        Atom("PublishValue"),
        integer(outcome.operation),
    ])?;
    put_site(out, result)?;
    out.extend_from_slice(&[List(4), Atom("ConvertHeldResult"), integer(held / 2)])?;
    put_site(out, result)?;
    put_site(out, parameter)?;
    out.extend_from_slice(&[List(3), Atom("CopyAndRetire")])?;
    put_site(out, held)?;
    put_site(out, delivery)?;
    out.extend_from_slice(&[List(2), Atom("Retire")])?;
    put_site(out, local)?;
    out.extend_from_slice(&[List(2), Atom("LeaveAndDeliver"), integer(delivery / 2)])?;
    Ok(edges)
}

fn color(
    budget: &Budget<'_, '_, '_>,
    sites: &[Option<Site>; SITE_BOUND],
    edges: &Edges,
) -> Result<[Option<usize>; SITE_BOUND]> {
    let mut colors = [None; SITE_BOUND];
    for (site, descriptor) in sites.iter().enumerate() {
        if descriptor.is_some() {
            budget.work(site + 1)?;
            let mut used = 0u16;
            for left in 0..site {
                if edges[left] & (1 << site) != 0 {
                    used |= 1u16 << colors[left].ok_or_else(invalid)?;
                }
            }
            let color = used.trailing_ones() as usize;
            require(color < 16)?;
            colors[site] = Some(color);
        }
    }
    Ok(colors)
}

fn encode_sites(
    out: &mut Buffer<'_, Token>,
    sites: &[Option<Site>; SITE_BOUND],
    colors: &[Option<usize>; SITE_BOUND],
) -> Result<()> {
    out.push(List(count(sites.iter().flatten().count())?))?;
    for (key, descriptor) in sites.iter().enumerate() {
        if let Some(site) = descriptor {
            out.push(List(5))?;
            put_site(out, key)?;
            out.extend_from_slice(&[
                Atom(site.kind),
                integer(site.owner),
                Atom(site.label),
                integer(colors[key].ok_or_else(invalid)?),
            ])?;
        }
    }
    Ok(())
}

fn final_slots(
    budget: &Budget<'_, '_, '_>,
    out: &mut Buffer<'_, Token>,
    slots: &[Option<Slot>; SITE_BOUND],
    colors: &[Option<usize>; SITE_BOUND],
) -> Result<()> {
    let mut latest: [Option<(usize, Slot)>; 16] = [None; 16];
    budget.work(SITE_BOUND)?;
    for (site, state) in slots.iter().enumerate() {
        if let Some(slot) = state {
            let color = colors[site].ok_or_else(invalid)?;
            if latest[color].map_or(true, |(_, prior)| slot.creation > prior.creation) {
                latest[color] = Some((site, *slot));
            }
        }
    }
    out.push(List(count(latest.iter().flatten().count())?))?;
    for (color, entry) in latest.iter().enumerate() {
        if let Some((site, slot)) = entry {
            out.extend_from_slice(&[List(10), integer(color)])?;
            put_site(out, *site)?;
            out.extend_from_slice(&[
                Atom(slot.state.label()),
                integer(slot.activation),
                integer(slot.generation),
                integer(slot.mask),
            ])?;
            put_value(out, slot.value)?;
            slot.kind.put_kind(out)?;
            out.extend_from_slice(&[integer(slot.lifecycle), integer(slot.outgoing)])?;
        }
    }
    Ok(())
}

pub(super) struct PathProof<'b> {
    pub(super) rows: Buffer<'b, Token>,
    pub(super) stops: Buffer<'b, Token>,
    pub(super) sites: Buffer<'b, Token>,
    pub(super) paths: Buffer<'b, Token>,
    pub(super) interference: Buffer<'b, Token>,
    pub(super) structural_only_interference: Buffer<'b, Token>,
    pub(super) conditional_success: Buffer<'b, Token>,
    pub(super) depth_sites: Buffer<'b, Token>,
    pub(super) maxima: [usize; 8],
}

pub(super) fn derive<'b>(
    budget: &'b Budget<'_, '_, '_>,
    plan: &NativePlanV1<'_>,
    ledger: &TrapCutLedger,
) -> Result<PathProof<'b>> {
    budget.work(OP_BOUND + CUT_BOUND)?;
    require(
        plan.root == ROOT && plan.operations.len() == OP_BOUND && ledger.rows.len() == CUT_BOUND,
    )?;
    for function in &plan.functions {
        require(function.blocks.len() == 1 && function.blocks[0].id == function.entry)?;
    }
    let schedule = super::super::contract::Schedule::reference();
    require(schedule.machine[..6] == [88, 136, 48, 64, 56, 24])?;
    let mut machine = Machine::new(budget, plan, ledger)?;
    let modeled = machine.run(budget)?;
    let mut proof = Proof::new(budget, plan, machine.cuts.as_slice())?;
    let outcome = proof.analyze()?;
    require(outcome == modeled && proof.storage_peak == machine.peak)?;
    let [frames, tasks, values] = machine.capacities;
    let maxima = [
        frames,
        tasks,
        values,
        proof.occupied_max,
        proof.row_count - proof.held_row_count,
        proof.depths[0],
        proof.depths[1],
        0,
    ];

    let mut conditional_success = budget.buffer(100)?;
    let structural = conditional(budget, &mut conditional_success, &proof, outcome)?;
    let mut all = proof.edges;
    let mut structural_only = [0; SITE_BOUND];
    budget.work(SITE_BOUND)?;
    for index in 0..SITE_BOUND {
        structural_only[index] = structural[index] & !all[index];
        all[index] |= structural[index];
    }
    let colors = color(budget, &proof.sites, &all)?;
    let mut interference = budget.buffer(250)?;
    put_edges(budget, &mut interference, &all)?;
    let mut structural_only_interference = budget.buffer(60)?;
    put_edges(budget, &mut structural_only_interference, &structural_only)?;
    let mut sites = budget.buffer(150)?;
    encode_sites(&mut sites, &proof.sites, &colors)?;

    let mut paths = budget.buffer(8400)?;
    paths.extend_from_slice(&[List(1), Map(12), Key("enqueues")])?;
    paths.extend_from_slice(machine.enqueues.as_slice())?;
    paths.push(Key("final_rows"))?;
    final_slots(budget, &mut paths, &proof.slots, &colors)?;
    paths.extend_from_slice(&[
        Key("frontiers"),
        integer(proof.frontier_count),
        Key("kind"),
        Int(0),
        Key("logical_storage_high_water"),
        integer(machine.peak),
        Key("max_occupied"),
        integer(proof.occupied_max),
        Key("maxima"),
    ])?;
    put_numbers(&mut paths, &maxima)?;
    paths.extend_from_slice(&[
        Key("outcome"),
        List(4),
        Atom("RangeTrap"),
        integer(outcome.operation),
        Atom(outcome.label),
        Int(outcome.value),
        Key("physical_activations"),
    ])?;
    paths.extend_from_slice(proof.physical.as_slice())?;
    paths.push(Key("rows"))?;
    paths.extend_from_slice(proof.rows.as_slice())?;
    paths.push(Key("selections"))?;
    paths.extend_from_slice(machine.selections.as_slice())?;
    paths.push(Key("stops"))?;
    paths.extend_from_slice(proof.stops.as_slice())?;
    Ok(PathProof {
        rows: proof.rows,
        stops: proof.stops,
        sites,
        paths,
        interference,
        structural_only_interference,
        conditional_success,
        depth_sites: proof.depth_sites,
        maxima,
    })
}
