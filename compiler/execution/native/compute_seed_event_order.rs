//! Source-positioned candidate carrier rows through the original initial binding.
//!
//! This component verifies the ordered cut and work protocol. Neither its
//! input rows nor success authenticate a carrier, product or invocation. The
//! caller must separately establish ownership of live slots and row history.

use super::{
    decode_work_intent, framing_is_bounded, reached_relationship_matches, template_item_matches,
    WorkIntent, WorkReplay,
};
use crate::{
    execution::{
        contract::Contract,
        native::{
            carrier::{N1EventV1, EVENT_CAPACITY, SLOT_CAPACITY},
            compute_plan,
            plan::{EventKind, NativePlanV1, PlanRole},
            validate,
        },
    },
    hir::{ExprKind, ExprType},
    mir::{Statement, Terminator},
};

const NONE: u32 = u32::MAX;
const STATE: u32 = 0x8000_0000;
const LIMIT: u32 = 3;
const NOMINAL_EVENTS: usize = 66;
const NOMINAL_LIMITS: Limits = (8, 2, 2, 1200);
type Limits = (u64, u32, u32, u64);

#[derive(Clone, Copy)]
enum Site {
    Root,
    Let,
    Call,
    Seed,
    Return,
    Build,
    Left,
    X,
    Next,
}

use Site::{Build, Call, Left, Let, Next, Return, Root, Seed, X};

impl Site {
    fn work(self) -> u32 {
        self as u32 + 1
    }

    fn parent(self) -> Option<Self> {
        match self {
            Root => None,
            Let | Next => Some(Root),
            Call => Some(Let),
            Seed => Some(Call),
            Return => Some(Seed),
            Build => Some(Return),
            Left | X => Some(Build),
        }
    }

    fn activation(self) -> u32 {
        match self {
            Root => 0,
            Let | Call | Seed | Next => 1,
            Return | Build | Left | X => 2,
        }
    }

    fn operand(self) -> (u16, u16) {
        match self {
            Call | Build => (0, 1),
            Left => (0, 2),
            X => (1, 2),
            _ => (u16::MAX, 0),
        }
    }
}

#[derive(Clone, Copy)]
struct Owner {
    operation: u32,
    function: u32,
    block: u32,
}

struct Shape {
    owners: [Owner; 9],
    local: u32,
    fields: [(u32, u64); 2],
}

impl Shape {
    fn derive(plan: &NativePlanV1<'_>, retained: &Contract<'_>) -> Option<Self> {
        validate::structural_approval(plan, retained, plan.root).ok()?;
        validate::edges(plan).ok()?;
        let shape = compute_plan::structure(plan).ok()?;
        let hold = validate::derive_hold_static_association(plan, shape.seed_call).ok()?;
        let root = retained.executable.function(plan.root).ok()?;
        let block = root.block(root.entry());
        let [Statement::Let { local, .. }] = block.statements() else {
            return None;
        };
        let Terminator::Goto { .. } = block.terminator() else {
            return None;
        };
        let seed = retained.executable.function(hold.callee).ok()?;
        let Terminator::Return { value } = seed.block(seed.entry()).terminator() else {
            return None;
        };
        let ExprKind::RecordConstruct { fields, .. } = &value.kind else {
            return None;
        };
        let [left, x] = fields.as_slice() else {
            return None;
        };
        if (left.field.0, x.field.0) != (1, 0) {
            return None;
        }
        let literal = |literal: &crate::hir::TypedExpr| {
            let (ExprKind::FormedRangeLiteral(value), ExprType::Range(ty)) =
                (&literal.kind, literal.ty)
            else {
                return None;
            };
            Some((u32::try_from(ty.0).ok()?, *value as u64))
        };
        let [left_id, x_id] = plan.operations.get(shape.record_build)?.children.as_slice() else {
            return None;
        };
        if hold.arguments != 0
            || hold.entry as usize != shape.seed_entry
            || hold.continuation != hold.call
            || plan
                .operations
                .get(hold.return_operation as usize)?
                .children
                .as_slice()
                != [shape.record_build]
        {
            return None;
        }
        let mut next = plan.operations.iter().enumerate().filter(|(_, op)| {
            op.function == plan.root
                && op.block == root.entry()
                && op.role == PlanRole::Terminator
                && op.statement == 1
        });
        let successor = next.next()?.0;
        if next.next().is_some() {
            return None;
        }
        let source_operations = [
            shape.root_entry,
            shape.initial_let,
            shape.seed_call,
            shape.seed_entry,
            hold.return_operation as usize,
            shape.record_build,
            *left_id,
            *x_id,
            successor,
        ];
        let mut owners = [Owner {
            operation: NONE,
            function: NONE,
            block: NONE,
        }; 9];
        for (owner, operation) in owners.iter_mut().zip(source_operations) {
            let row = plan.operations.get(operation)?;
            *owner = Owner {
                operation: u32::try_from(operation).ok()?,
                function: u32::try_from(row.function.0).ok()?,
                block: u32::try_from(row.block.0).ok()?,
            };
        }
        Some(Self {
            owners,
            local: u32::try_from(local.0).ok()?,
            fields: [literal(&left.value)?, literal(&x.value)?],
        })
    }

    fn owner(&self, site: Site) -> Owner {
        self.owners[site as usize]
    }
}

fn pack(low: u32, high: u32) -> u64 {
    u64::from(low) | (u64::from(high) << 32)
}

fn split(value: u64) -> (u32, u32) {
    (value as u32, (value >> 32) as u32)
}

struct Tape<'s, 'g> {
    shape: &'s Shape,
    geometry: std::slice::Iter<'g, crate::execution::native::plan::GeometryCut>,
    events: Vec<N1EventV1>,
    fuel: u64,
}

impl Tape<'_, '_> {
    fn row(
        &mut self,
        site: Site,
        kind: u32,
        activation: u32,
        subject: u32,
        payload0: u64,
        payload1: u64,
    ) {
        let Owner {
            operation,
            function,
            block,
        } = self.shape.owner(site);
        self.events.push(N1EventV1 {
            sequence: self.events.len() as u64,
            kind,
            function,
            block,
            operation,
            activation,
            subject,
            payload0,
            payload1,
        });
    }

    fn reach(&mut self, site: Site) {
        self.row(site, 1, site.activation(), 1, self.fuel, self.fuel + 1);
        self.fuel += 1;
        let (parent_work, parent_operation) = site.parent().map_or((0, NONE), |parent| {
            (parent.work(), self.shape.owner(parent).operation)
        });
        let (ordinal, arity) = site.operand();
        self.row(
            site,
            2,
            site.activation(),
            site.work(),
            pack(parent_work, u32::from(ordinal) | (u32::from(arity) << 16)),
            pack(parent_operation, parent_operation),
        );
    }

    fn depth(&mut self, site: Site, kind: u32, prior: u64) {
        self.row(site, 1, site.activation(), kind, prior, prior + 1);
    }

    fn storage(&mut self, site: Site, activation: u32) -> Option<()> {
        let cut = self.geometry.next()?;
        if cut.operation as u32 != self.shape.owner(site).operation || !cut.succeeded {
            return None;
        }
        self.row(
            site,
            1,
            activation,
            4,
            cut.current_bytes,
            cut.prospective_bytes,
        );
        Some(())
    }

    fn suspend(&mut self, site: Site, child: Site, reason: u32) {
        self.row(
            site,
            3,
            site.activation(),
            site.work(),
            pack(child.work(), self.shape.owner(child).operation),
            pack(self.shape.owner(site).operation, reason),
        );
    }

    fn complete(&mut self, site: Site, activation: u32, next: Site, disposition: u32, color: u32) {
        self.row(
            site,
            4,
            activation,
            site.work(),
            pack(disposition, color),
            pack(next.work(), self.shape.owner(next).operation),
        );
    }

    fn write(&mut self, site: Site, activation: u32, color: u16, kind: u32, value: (u64, u64)) {
        self.row(
            site,
            7,
            activation,
            u32::from(color) | (kind << 16),
            value.0,
            value.1,
        );
    }

    fn reserve(
        &mut self,
        site: Site,
        activation: u32,
        color: u16,
        role: u16,
        subject: u32,
        nominal: u32,
    ) {
        // All five semantic identities are first-use at this boundary. Builder
        // and LOCAL may reuse the physical color without aliasing the generation.
        self.write(
            site,
            activation,
            color,
            1,
            (pack(1, (1 << 16) | u32::from(role)), pack(subject, nominal)),
        );
    }

    fn move_value(&mut self, site: Site, activation: u32, source: u16, target: u16) {
        self.row(
            site,
            8,
            activation,
            u32::from(source) | (u32::from(target) << 16),
            pack(1, 1),
            pack(1, 2),
        );
    }

    fn finish_normal(&mut self, [local, result, builder, left, x]: [u16; 5]) -> Option<()> {
        self.reach(Root);
        self.depth(Root, 2, 0);
        self.storage(Root, 0)?;
        self.row(
            Root,
            5,
            0,
            1,
            pack(self.shape.owner(Root).function, NONE),
            pack(NONE, 0xffff_0000),
        );
        self.storage(Root, 1)?;

        self.reach(Let);
        for _ in 0..3 {
            self.storage(Let, 1)?;
        }
        self.suspend(Let, Call, 1);
        self.reach(Call);
        self.depth(Call, 3, 0);
        self.suspend(Call, Seed, 2);

        self.reach(Seed);
        self.depth(Seed, 2, 1);
        self.storage(Seed, 1)?;
        let call = self.shape.owner(Call).operation;
        self.row(
            Seed,
            5,
            1,
            2,
            pack(self.shape.owner(Seed).function, call),
            pack(call, u32::from(result) << 16),
        );
        self.reach(Return);
        self.storage(Return, 2)?;
        self.suspend(Return, Build, 1);
        self.reach(Build);
        self.depth(Build, 3, 0);
        self.storage(Build, 2)?;
        self.storage(Build, 2)?;
        for ((site, color), (nominal, bits)) in
            [(Left, left), (X, x)].into_iter().zip(self.shape.fields)
        {
            self.suspend(Build, site, 1);
            self.reach(site);
            self.depth(site, 3, 1);
            self.storage(site, 2)?;
            self.reserve(site, 2, color, 3, self.shape.owner(site).operation, nominal);
            self.write(site, 2, color, 3, (bits, 0));
            self.complete(site, 2, Build, 1, u32::from(color));
        }

        self.storage(Build, 2)?;
        self.reserve(
            Build,
            2,
            builder,
            4,
            self.shape.owner(Build).operation,
            STATE,
        );
        let [(_, left_bits), (_, x_bits)] = self.shape.fields;
        self.write(Build, 2, builder, 2, (0, left_bits));
        self.write(Build, 2, left, 4, (0, 0));
        self.write(Build, 2, builder, 2, (x_bits, left_bits));
        self.write(Build, 2, x, 4, (0, 0));
        self.storage(Build, 2)?;
        self.write(Build, 2, builder, 3, (x_bits, left_bits));
        self.complete(Build, 2, Return, 1, u32::from(builder));

        self.storage(Return, 2)?;
        self.reserve(Return, 1, result, 6, call, STATE);
        self.move_value(Return, 2, builder, result);
        self.row(
            Return,
            6,
            1,
            2,
            pack(self.shape.owner(Return).operation, call),
            pack(u32::from(result), 1),
        );
        self.complete(Return, 2, Seed, 1, u32::from(result));
        self.complete(Seed, 2, Call, 1, u32::from(result));
        self.complete(Call, 1, Let, 1, u32::from(result));

        self.storage(Let, 1)?;
        self.reserve(Let, 1, local, 2, self.shape.local, STATE);
        self.move_value(Let, 1, result, local);
        self.complete(Let, 1, Next, 3, NONE);
        (self.geometry.next().is_none() && self.events.len() == NOMINAL_EVENTS).then_some(())
    }

    fn truncate_at_limit(&mut self, allowed: Limits) -> Option<()> {
        let limits = [
            allowed.0,
            u64::from(allowed.1),
            u64::from(allowed.2),
            allowed.3,
        ];
        if limits.contains(&0) {
            return None;
        }
        let Some(cut_index) = self
            .events
            .iter()
            .position(|row| row.kind == 1 && row.payload1 > limits[row.subject as usize - 1])
        else {
            return Some(());
        };
        self.truncate_at_cut(cut_index)
    }

    // A caller selecting an interior cut directly assumes the earlier cuts
    // passed. That conditional edge need not have a fixed-limit neighbor.
    fn truncate_at_cut(&mut self, cut_index: usize) -> Option<()> {
        let cut = *self.events.get(cut_index)?;
        if cut.kind != 1 {
            return None;
        }
        let site = [Root, Let, Call, Seed, Return, Build, Left, X]
            .into_iter()
            .find(|&site| self.shape.owner(site).operation == cut.operation)?;
        // A denied fuel charge still has its selected OP_REACHED.
        self.events
            .truncate(cut_index + if cut.subject == 1 { 2 } else { 1 });
        let high = self
            .events
            .iter()
            .filter(|row| row.kind == 1 && row.subject == 4)
            .map(|row| row.payload1)
            .max()
            .unwrap_or(0);
        let fuel = self
            .events
            .iter()
            .filter(|row| row.kind == 1 && row.subject == 1)
            .count()
            .checked_sub(usize::from(cut.subject == 1))? as u64;
        self.row(
            site,
            13,
            cut.activation,
            cut.subject,
            cut.payload0,
            cut.payload1,
        );
        // The current activation is zero before root entry, one in the caller
        // or while admission of seed is still pending, and two inside seed.
        // After the earlier limit successes, the first parent work in each
        // live activation is exactly its innermost open ancestor.
        for activation in (1..=cut.activation).rev() {
            let mut parent = site.parent();
            let mut ancestor = NONE;
            while let Some(work) = parent {
                let work_activation = match work {
                    Root => 1,
                    Seed => 2,
                    _ => work.activation(),
                };
                if work_activation == activation {
                    ancestor = self.shape.owner(work).operation;
                    break;
                }
                parent = work.parent();
            }
            self.row(
                site,
                6,
                activation - 1,
                activation,
                pack(cut.operation, ancestor),
                pack(NONE, LIMIT),
            );
        }
        self.row(site, 14, cut.activation, cut.subject + 3, fuel, high);
        Some(())
    }
}

/// Pre-emission byte proposal for this bounded source interval. The color
/// assignment is a separate input proof. These bytes are never native evidence.
pub(in crate::execution::native) fn propose(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    limits: Limits,
    colors: [u16; 5],
) -> Option<Vec<N1EventV1>> {
    if colors.iter().any(|&row| usize::from(row) >= SLOT_CAPACITY) {
        return None;
    }
    let shape = Shape::derive(plan, retained)?;
    let geometry = compute_plan::seed_initialization_geometry(plan).ok()?;
    let mut events = Vec::new();
    events.try_reserve_exact(NOMINAL_EVENTS + 4).ok()?;
    let mut tape = Tape {
        shape: &shape,
        geometry: geometry.rows().iter(),
        events,
        fuel: 0,
    };
    tape.finish_normal(colors)?;
    tape.truncate_at_limit(limits)?;
    Some(tape.events)
}

/// Propose the local denying edge at a selected nominal template position.
/// The earlier admissions are premises of this conditional path. A caller
/// must never describe this as an execution with a fixed storage limit.
pub(in crate::execution::native) fn propose_conditional(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: [u16; 5],
    operation: u32,
    cut_template_index: usize,
) -> Option<Vec<N1EventV1>> {
    let shape = Shape::derive(plan, retained)?;
    let events = propose(plan, retained, NOMINAL_LIMITS, colors)?;
    let (cut_index, cut) = events
        .iter()
        .enumerate()
        .filter(|(_, event)| event.operation == operation)
        .nth(cut_template_index)?;
    if cut.kind != 1 {
        return None;
    }
    let mut tape = Tape {
        shape: &shape,
        geometry: [].iter(),
        events,
        fuel: 8,
    };
    tape.truncate_at_cut(cut_index)?;
    check_expected(plan, &tape.events, &tape.events).then_some(tape.events)
}

/// Compare an independently supplied candidate slice against source order,
/// then replay its actual work linkage. The caller still owns slot replay,
/// admission association and evidence accounting for an eventual full trace.
pub(in crate::execution::native) fn check_rows(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    limits: Limits,
    colors: [u16; 5],
    rows: &[N1EventV1],
) -> bool {
    let Some(expected) = propose(plan, retained, limits, colors) else {
        return false;
    };
    check_expected(plan, rows, &expected)
}

fn check_expected(plan: &NativePlanV1<'_>, rows: &[N1EventV1], expected: &[N1EventV1]) -> bool {
    if rows.len() != expected.len() || !framing_is_bounded(rows, EVENT_CAPACITY) {
        return false;
    }
    let Ok(mut replay) = WorkReplay::new(20_000_000, 20_000_000) else {
        return false;
    };
    // Site indices identify roles in the template, never actual work IDs.
    // The received monotone IDs may have gaps.
    let mut names = [0; 10];
    let mut bind = |name: u32, actual: u32| {
        let Some(prior) = names.get_mut(name as usize) else {
            return false;
        };
        if name == 0 {
            return actual == 0;
        }
        if *prior == 0 {
            *prior = actual;
        }
        actual != 0 && *prior == actual
    };
    for (event, want) in rows.iter().zip(expected) {
        if (
            event.kind,
            event.function,
            event.block,
            event.operation,
            event.activation,
        ) != (
            want.kind,
            want.function,
            want.block,
            want.operation,
            want.activation,
        ) {
            return false;
        }
        match decode_work_intent(event) {
            Some(intent) => {
                if !bind(want.subject, event.subject) {
                    return false;
                }
                let (a, b) = split(event.payload0);
                let (x, y) = split(want.payload0);
                let (c, d) = split(event.payload1);
                let (u, v) = split(want.payload1);
                let valid = match intent {
                    WorkIntent::Reached {
                        parent,
                        operand,
                        arity,
                        continuation,
                        producer,
                        ..
                    } => {
                        let parent_operation = if parent == 0 {
                            Some(NONE)
                        } else {
                            replay
                                .work
                                .get(&parent)
                                .map(|row| row.reached_event.operation)
                        };
                        bind(x, a)
                            && b == y
                            && (c, d) == (u, v)
                            && parent_operation.is_some_and(|op| {
                                reached_relationship_matches(
                                    plan,
                                    event,
                                    op,
                                    operand,
                                    arity,
                                    continuation,
                                    producer,
                                    None,
                                )
                            })
                    }
                    WorkIntent::Suspend { .. } => bind(x, a) && b == y && (c, d) == (u, v),
                    WorkIntent::Complete { .. } => (a, b) == (x, y) && bind(u, c) && d == v,
                };
                if !valid || !replay.apply(event, intent) {
                    return false;
                }
            }
            None if event == want => {
                if event.kind == 5 {
                    let Some(work) = replay.current_work else {
                        return false;
                    };
                    let Some(entry) = replay.work.get_mut(&work) else {
                        return false;
                    };
                    if entry.reached_event.operation != event.operation
                        || entry.entered_activation.replace(event.subject).is_some()
                    {
                        return false;
                    }
                }
            }
            None => return false,
        }
    }
    if let Some((index, stop)) = rows.iter().enumerate().find(|(_, row)| row.kind == 13) {
        let Some(work) = replay.current_work else {
            return false;
        };
        let leaves = &rows[index + 1..rows.len() - 1];
        replay.reached_terminal_leaves_match(work, stop.operation, LIMIT, leaves)
    } else {
        // The original Goto is assigned by Let completion and unselected.
        // Root entry remains open until the whole compute invocation returns.
        replay.work.len() == 8
            && replay.open_count == 1
            && replay.current_work == Some(names[Root.work() as usize])
            && replay
                .successor
                .is_some_and(|successor| successor.work == names[Next.work() as usize])
    }
}

/// With fixed nonzero limits the earliest denied gate is the first denial
/// over four independent dimensions. Trying the immediate lower neighbor of
/// each prospective gate covers every distinct reachable first failure.
/// The conditional paths separately include a denial at each of the 29 cuts.
pub(in crate::execution::native) fn check_all_paths(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: [u16; 5],
) -> bool {
    let Some(shape) = Shape::derive(plan, retained) else {
        return false;
    };
    let Some(nominal) = propose(plan, retained, NOMINAL_LIMITS, colors) else {
        return false;
    };
    let mut count = (0, 0);
    for (index, cut) in nominal.iter().enumerate().filter(|(_, row)| row.kind == 1) {
        let mut conditional = Tape {
            shape: &shape,
            geometry: [].iter(),
            events: nominal.clone(),
            fuel: 8,
        };
        if conditional.truncate_at_cut(index).is_none()
            || !check_expected(plan, &conditional.events, &conditional.events)
        {
            return false;
        }
        count.0 += 1;
        let lower = cut.payload1 - 1;
        if lower == 0 {
            continue; // Zero limits reject before entry.
        }
        let mut limits = NOMINAL_LIMITS;
        match cut.subject {
            1 => limits.0 = lower,
            2 => limits.1 = lower as u32,
            3 => limits.2 = lower as u32,
            4 => limits.3 = lower,
            _ => return false,
        }
        let first = nominal
            .iter()
            .position(|row| row.kind == 1 && row.subject == cut.subject && row.payload1 > lower);
        if first == Some(index) {
            count.1 += 1;
            let Some(fixed) = propose(plan, retained, limits, colors) else {
                return false;
            };
            if fixed != conditional.events {
                return false;
            }
        }
    }
    count == (29, 21)
}

/// Bind the nominal interleaved candidate tape to the independently installed
/// local templates in a disposable plan. The only deferred item is the root
/// Entry completion, which belongs to a later ordinary work boundary.
pub(in crate::execution::native) fn check_installed(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    colors: [u16; 5],
) -> bool {
    let Some(shape) = Shape::derive(plan, retained) else {
        return false;
    };
    let Some(nominal) = propose(plan, retained, NOMINAL_LIMITS, colors) else {
        return false;
    };
    if !check_expected(plan, &nominal, &nominal) {
        return false;
    }
    let mut next_row = [0usize; 8];
    for row in &nominal {
        let Some(site) = shape.owners[..8]
            .iter()
            .position(|owner| owner.operation == row.operation)
        else {
            return false;
        };
        if !template_item_matches(plan, row.operation as usize, next_row[site], row) {
            return false;
        }
        next_row[site] += 1;
    }
    shape.owners[..8]
        .iter()
        .zip(next_row)
        .enumerate()
        .all(|(site, (owner, used))| {
            let Some(facts) = plan.operations[owner.operation as usize].facts.as_ref() else {
                return false;
            };
            if site == Root as usize {
                facts.template.len() == used + 1
                    && facts.template[used].kind == EventKind::OpComplete
            } else {
                facts.template.len() == used
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::execution::native::{admit, fixture::Fixture, plan};

    const COLORS: [u16; 5] = [0, 1, 0, 2, 3];
    const NOMINAL: Limits = NOMINAL_LIMITS;

    fn renumber(rows: &mut [N1EventV1]) {
        for (index, event) in rows.iter_mut().enumerate() {
            event.sequence = index as u64;
        }
    }

    #[test]
    fn compute_seed_candidate_order_rejects_work_and_slot_substitutions() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let retained =
            admit::admit(&fixture, fixture.executable().entry("compute").unwrap()).unwrap();
        let plan = plan::lower(&fixture, &retained).unwrap();
        let nominal = propose(&plan, &retained, NOMINAL, COLORS).unwrap();
        assert!(check_rows(&plan, &retained, NOMINAL, COLORS, &nominal));

        let complete_ops: Vec<_> = nominal
            .iter()
            .filter(|row| row.kind == 4)
            .map(|row| row.operation)
            .collect();
        assert_eq!(complete_ops, [33, 34, 32, 31, 30, 2, 1]);
        assert_eq!(nominal.iter().filter(|row| row.kind == 1).count(), 29);
        assert_eq!(nominal.iter().filter(|row| row.kind == 3).count(), 5);
        let next = nominal.last().unwrap();
        assert_eq!(
            (next.kind, next.operation, (next.payload1 >> 32) as u32),
            (4, 1, 3)
        );

        // A lawful candidate need not use contiguous dynamic work IDs.
        let mut sparse = nominal.clone();
        for row in &mut sparse {
            if (2..=4).contains(&row.kind) {
                row.subject *= 11;
                let (a, b) = split(row.payload0);
                let (c, d) = split(row.payload1);
                if row.kind == 4 {
                    row.payload1 = pack(c * 11, d);
                } else {
                    row.payload0 = pack(a * 11, b);
                }
            }
        }
        assert!(check_rows(&plan, &retained, NOMINAL, COLORS, &sparse));

        let rejected = |rows: &mut Vec<N1EventV1>| {
            renumber(rows);
            assert!(framing_is_bounded(rows, EVENT_CAPACITY));
            assert!(!check_rows(&plan, &retained, NOMINAL, COLORS, rows));
        };
        let mut wrong = nominal.clone();
        let right = wrong
            .iter_mut()
            .find(|row| row.kind == 2 && row.operation == 34)
            .unwrap();
        right.payload0 = pack(right.payload0 as u32, 2 << 16); // repeat the left ordinal
        rejected(&mut wrong);

        let mut wrong = nominal.clone();
        let call = wrong
            .iter_mut()
            .find(|row| row.kind == 3 && row.operation == 2)
            .unwrap();
        call.payload0 = pack(call.subject, (call.payload0 >> 32) as u32); // self-suspension
        rejected(&mut wrong);

        let mut wrong = nominal.clone();
        let resumed = wrong
            .iter_mut()
            .rfind(|row| row.kind == 1 && row.operation == 1)
            .unwrap();
        resumed.operation = 2; // Call and Let share a block but do not share cut ownership.
        rejected(&mut wrong);

        let mut wrong = nominal.clone();
        let partial = wrong
            .iter()
            .position(|row| row.kind == 7 && row.subject >> 16 == 2)
            .unwrap();
        wrong.swap(partial, partial + 1); // vacate before the corresponding field Copy
        rejected(&mut wrong);

        let mut wrong = nominal.clone();
        let publication = wrong
            .iter()
            .rposition(|row| row.kind == 1 && row.operation == 1)
            .unwrap();
        wrong.swap(publication, publication + 1); // reserve the destination before the cut
        rejected(&mut wrong);

        let mut wrong = nominal.clone();
        let moved = wrong
            .iter_mut()
            .find(|row| row.kind == 8 && row.operation == 1)
            .unwrap();
        moved.payload0 = pack(1, 2); // another physical use does not advance LOCAL's generation
        rejected(&mut wrong);

        let mut wrong = nominal.clone();
        wrong.remove(
            nominal
                .iter()
                .position(|row| row.kind == 4 && row.operation == 31)
                .unwrap(),
        );
        rejected(&mut wrong);

        let mut wrong = nominal.clone();
        let done = wrong.pop().unwrap();
        wrong.push(N1EventV1 {
            operation: 0,
            ..done
        });
        wrong.push(done); // root Entry cannot complete at this local boundary
        rejected(&mut wrong);
    }

    #[test]
    fn compute_seed_candidate_terminal_order_excludes_abandoned_work() {
        let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
        let retained =
            admit::admit(&fixture, fixture.executable().entry("compute").unwrap()).unwrap();
        let plan = plan::lower(&fixture, &retained).unwrap();
        assert!(check_all_paths(&plan, &retained, COLORS));
        for limits in [
            (3, 2, 2, 1200),
            (8, 1, 2, 1200),
            (8, 2, 1, 1200),
            (8, 2, 2, 1199),
        ] {
            let rows = propose(&plan, &retained, limits, COLORS).unwrap();
            assert!(
                check_rows(&plan, &retained, limits, COLORS, &rows),
                "{limits:?}"
            );
        }
        let lower = (8, 2, 2, 1199);
        let stopped = propose(&plan, &retained, lower, COLORS).unwrap();
        let marker = stopped.iter().position(|row| row.kind == 13).unwrap();
        assert_eq!(
            (
                stopped[marker].operation,
                stopped[marker].subject,
                stopped[marker].payload0,
                stopped[marker].payload1
            ),
            (32, 4, 1152, 1200),
        );
        assert_eq!(
            stopped[marker + 1..]
                .iter()
                .map(|row| (row.kind, row.subject))
                .collect::<Vec<_>>(),
            [(6, 2), (6, 1), (14, 7)],
        );
        assert_eq!(
            stopped
                .iter()
                .filter(|row| row.kind == 4)
                .map(|row| row.operation)
                .collect::<Vec<_>>(),
            [33, 34],
        );

        let mut crossed = stopped.clone();
        crossed.swap(marker + 1, marker + 2); // root cannot leave before seed
        renumber(&mut crossed);
        assert!(framing_is_bounded(&crossed, EVENT_CAPACITY));
        assert!(!check_rows(&plan, &retained, lower, COLORS, &crossed));

        let mut spurious = stopped.clone();
        let complete = propose(&plan, &retained, NOMINAL, COLORS)
            .unwrap()
            .into_iter()
            .find(|row| row.kind == 4 && row.operation == 30)
            .unwrap();
        spurious.insert(marker, complete);
        renumber(&mut spurious);
        assert!(framing_is_bounded(&spurious, EVENT_CAPACITY));
        assert!(!check_rows(&plan, &retained, lower, COLORS, &spurious));
    }
}
