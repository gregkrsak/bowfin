//! Source-bound first `seed()` hold and slot transitions on an unsealed
//! pre-emission event proposal. Ordinary capture has a separate custody
//! checker. This component does not authenticate a native invocation.

use super::{
    compute_seed_event_order, fa6_record_pair_matches, CallHoldBinding, CallHoldReplay,
    ObservedChild, SlotIntent, SlotReplay,
};
use crate::{
    execution::{
        contract::Contract,
        native::{
            carrier::N1EventV1,
            compute_join_budget::Budget,
            compute_plan, liveness,
            plan::{GeometryCut, NativePlanV1, PlanRole},
            validate, Attempt,
        },
        ExecutionError,
    },
    hir::{ExprKind, ExprType, FunctionId, LocalId, RecordId},
    mir::{Statement, Terminator},
};

const ROOT: FunctionId = FunctionId(2);
const SEED: FunctionId = FunctionId(0);
const STATE: u32 = 0x8000_0000;
const ROOT_ACTIVATION: u32 = 1;
const SEED_ACTIVATION: u32 = 2;
const FIRST_GENERATION: u32 = 1;

#[derive(Clone, Copy)]
struct Literal {
    operation: u32,
    field: u32,
    nominal: u32,
    bits: u64,
}

#[derive(Clone, Copy)]
pub(in crate::execution::native) struct SeedHoldSource {
    executable: *const crate::execution::CheckedExecutable,
    initial_let: u32,
    local_subject: u32,
    builder: u32,
    fields: [Literal; 2],
    hold: CallHoldBinding,
    /// LOCAL, CALL_RESULT, RECORD_BUILD, first child, second child.
    colors: [u16; 5],
}

type Source = SeedHoldSource;

fn rejected(reason: &'static str) -> ExecutionError {
    ExecutionError::integrity(reason)
}

fn require(condition: bool, reason: &'static str) -> Result<(), ExecutionError> {
    condition.then_some(()).ok_or_else(|| rejected(reason))
}

const SOURCE: &str = "N1 compute seed hold source and coloring";
const ENTER: &str = "N1 compute seed hold activation entry";
const HISTORY: &str = "N1 compute seed held row history";
const EXTENT: &str = "N1 compute seed slot transition extent";
const LITERAL: &str = "N1 compute seed held literal custody";
const CONSTRUCTOR: &str = "N1 compute seed written-order constructor custody";
const RETURN: &str = "N1 compute seed Return hold conversion";
const BINDING: &str = "N1 compute seed initial Let destination";
const MOVE: &str = "N1 compute seed record transfer";
const TERMINAL: &str = "N1 compute seed hold abandonment";

impl Source {
    fn derive(plan: &NativePlanV1<'_>, retained: &Contract<'_>) -> Result<Self, ExecutionError> {
        validate::structural_approval(plan, retained, ROOT)?;
        validate::edges(plan)?;
        validate::relationships(plan)?;
        Self::derive_source(plan, retained, &|_| Ok(()))
    }

    fn derive_source(
        plan: &NativePlanV1<'_>,
        retained: &Contract<'_>,
        work: validate::SourceWork<'_>,
    ) -> Result<Self, ExecutionError> {
        let shape = compute_plan::structure_from_source(plan, work)?;
        let association =
            validate::hold_static_association_from_source(plan, shape.seed_call, work)?;
        require(
            association.caller == ROOT
                && association.callee == SEED
                && association.arguments == 0
                && association.entry as usize == shape.seed_entry,
            SOURCE,
        )?;
        let compute = validate::source_function(plan, ROOT, work)?;
        let [Statement::Let {
            local, initializer, ..
        }] = validate::source_block(compute, compute.entry(), work)?.statements()
        else {
            return Err(rejected(SOURCE));
        };
        require(
            *local == LocalId(0)
                && initializer.ty == ExprType::Record(RecordId(0))
                && matches!(&initializer.kind, ExprKind::Call { function, arguments }
                    if *function == SEED && arguments.is_empty()),
            SOURCE,
        )?;
        let seed = validate::source_function(plan, SEED, work)?;
        let Terminator::Return { value } =
            validate::source_block(seed, seed.entry(), work)?.terminator()
        else {
            return Err(rejected(SOURCE));
        };
        let ExprKind::RecordConstruct { record, fields } = &value.kind else {
            return Err(rejected(SOURCE));
        };
        require(*record == RecordId(0) && fields.len() == 2, SOURCE)?;
        let constructor = &plan.operations[shape.record_build];
        let [left, right] = constructor.children.as_slice() else {
            return Err(rejected(SOURCE));
        };
        require(
            constructor.function == SEED
                && validate::expression_matches(
                    constructor
                        .expression
                        .as_ref()
                        .ok_or_else(|| rejected(SOURCE))?,
                    value,
                    work,
                )?
                && plan.operations[association.return_operation as usize]
                    .children
                    .as_slice()
                    == [shape.record_build],
            SOURCE,
        )?;
        let field = |index: usize, child: usize| -> Result<Literal, ExecutionError> {
            work(1)?;
            let field = &fields[index];
            let (ExprKind::FormedRangeLiteral(number), ExprType::Range(nominal)) =
                (&field.value.kind, field.value.ty)
            else {
                return Err(rejected(SOURCE));
            };
            let id = field.field.0;
            let declared = retained
                .executable
                .program
                .fields()
                .get(id)
                .ok_or_else(|| rejected(SOURCE))?;
            let range = retained
                .executable
                .program
                .ranges()
                .get(nominal.0)
                .ok_or_else(|| rejected(SOURCE))?;
            require(
                id == 1 - index
                    && declared.range_type() == Some(nominal)
                    && (range.min..=range.max).contains(number)
                    && validate::expression_matches(
                        plan.operations[child]
                            .expression
                            .as_ref()
                            .ok_or_else(|| rejected(SOURCE))?,
                        &field.value,
                        work,
                    )?
                    && validate_operand(plan, shape.record_build, index, child, work)?,
                SOURCE,
            )?;
            Ok(Literal {
                operation: child as u32,
                field: id as u32,
                nominal: nominal.0 as u32,
                bits: *number as u64,
            })
        };
        let fields = [field(0, *left)?, field(1, *right)?];
        let sites = compute_plan::value_sites_from_source(plan, &shape, work)?;
        use liveness::SiteRole::{CallResult, Expression, Local, RecordBuild};
        let selected = [
            (shape.initial_let, Local),
            (shape.seed_call, CallResult),
            (shape.record_build, RecordBuild),
            (*left, Expression),
            (*right, Expression),
        ];
        work(selected.len())?;
        let mut keys = [liveness::ValueSite {
            operation: 0,
            within_operation: 0,
        }; 5];
        for ((operation, role), key) in selected.into_iter().zip(&mut keys) {
            work(sites.len())?;
            let mut matching = sites
                .iter()
                .filter(|site| site.key.operation as usize == operation);
            let site = matching.next().ok_or_else(|| rejected(SOURCE))?;
            require(site.role == role && matching.next().is_none(), SOURCE)?;
            *key = site.key;
        }
        // No other value site precedes seed's exit on an original compute
        // path. The stopped traces are prefixes of these occupation intervals.
        // CallResult occupies its color from the hold onward, across
        // conversion. LOCAL starts only after the builder's outgoing Move.
        let edges = [(0, 1), (1, 2), (1, 3), (1, 4), (2, 3), (2, 4), (3, 4)];
        work(5)?;
        let mut colors = [0; 5];
        liveness::color_into(&keys, &edges, &mut colors, work)?;
        Ok(Self {
            executable: retained.executable,
            initial_let: shape.initial_let as u32,
            local_subject: local.0 as u32,
            builder: shape.record_build as u32,
            fields,
            hold: CallHoldBinding {
                activation: SEED_ACTIVATION,
                parent: ROOT_ACTIVATION,
                caller: ROOT.0 as u32,
                callee: SEED.0 as u32,
                entry: association.entry,
                call: association.call,
                continuation: association.continuation,
                return_operation: association.return_operation,
                arguments: association.arguments,
                result_row: colors[1],
                result_kind: 3,
                result_nominal: STATE,
            },
            colors,
        })
    }

    pub(in crate::execution::native) fn colors(&self) -> [u16; 5] {
        self.colors
    }

    fn reserve(&self, slot: u16, operation: u32, activation: u32, role: u16) -> SlotIntent {
        let (owner, subject, kind, nominal) = match role {
            2 => (self.hold.caller, self.local_subject, 3, STATE),
            3 => {
                let field = self
                    .fields
                    .iter()
                    .find(|field| field.operation == operation)
                    .unwrap();
                (self.hold.callee, operation, 2, field.nominal)
            }
            4 => (self.hold.callee, operation, 3, STATE),
            6 => (self.hold.caller, self.hold.call, 3, STATE),
            _ => unreachable!(),
        };
        // FC6 generations belong to a semantic identity. Row reuse after the
        // builder's Move changes physical history, not LOCAL's first ordinal.
        SlotIntent::Reserve {
            slot,
            owner,
            subject,
            role,
            kind,
            nominal,
            activation,
            generation: FIRST_GENERATION,
        }
    }
}

fn validate_operand(
    plan: &NativePlanV1<'_>,
    parent: usize,
    ordinal: usize,
    child: usize,
    work: validate::SourceWork<'_>,
) -> Result<bool, ExecutionError> {
    work(plan.relationships.len())?;
    Ok(plan
        .operations
        .get(child)
        .is_some_and(|operation| operation.role == PlanRole::Expression)
        && plan
            .relationships
            .iter()
            .filter(|edge| {
                edge.operation as usize == child
                    && edge.parent_operation as usize == parent
                    && edge.producer_operation as usize == parent
                    && edge.continuation_operation as usize == parent
                    && usize::from(edge.operand_ordinal) == ordinal
                    && edge.parent_operand_arity == 2
            })
            .count()
            == 1)
}

pub(in crate::execution::native) fn prepare_accounted(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    budget: &Budget<'_, '_, '_>,
) -> Result<SeedHoldSource, ExecutionError> {
    validate::structural_approval_accounted(plan, retained, budget)?;
    validate::edges_accounted(plan, retained, budget)?;
    validate::relationships_accounted(plan, budget)?;
    Source::derive_source(plan, retained, &|units| budget.work(units))
}

fn storage_passed(events: &[N1EventV1], operation: u32, limit: u64) -> bool {
    events.last().is_some_and(|cut| {
        cut.kind == 1
            && cut.subject == 4
            && cut.operation == operation
            && cut.payload0 <= cut.payload1
            && cut.payload1 <= limit
    })
}

fn observes_child(events: &[N1EventV1], field: Literal, color: u16) -> bool {
    events
        .iter()
        .filter(|row| {
            row.kind == 4
                && row.operation == field.operation
                && row.activation == SEED_ACTIVATION
                && row.payload0 == (1 | (u64::from(color) << 32))
        })
        .count()
        == 1
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    FixedStorage(u64),
    ConditionalPrefix,
    RecordPublicationDenied,
    SeedReturnDenied,
    ResumedLetDenied,
}

impl Case {
    fn conditional_cut(self, source: &Source) -> Option<(u32, u32, usize, usize)> {
        match self {
            Self::RecordPublicationDenied => Some((source.builder, SEED_ACTIVATION, 9, 13)),
            Self::SeedReturnDenied => Some((source.hold.return_operation, SEED_ACTIVATION, 10, 4)),
            Self::ResumedLetDenied => Some((source.initial_let, ROOT_ACTIVATION, 12, 6)),
            Self::FixedStorage(_) | Self::ConditionalPrefix => None,
        }
    }
}

fn replay(source: &Source, case: Case, records: &[N1EventV1]) -> Result<(), ExecutionError> {
    let mut slots = SlotReplay::new(1_048_576, 20_000_000).map_err(|_| rejected(HISTORY))?;
    let mut replay =
        CallHoldReplay::new(ROOT_ACTIVATION, &mut slots).ok_or_else(|| rejected(HISTORY))?;
    replay_with(source, case, records, &mut replay, &|_| Ok(()))
}

fn replay_with(
    source: &Source,
    case: Case,
    records: &[N1EventV1],
    replay: &mut CallHoldReplay<'_, '_>,
    work: validate::SourceWork<'_>,
) -> Result<(), ExecutionError> {
    use SlotIntent::{Transfer, Vacate, Write};
    let [local, held, builder, left, right] = source.colors;
    let mut entry = false;
    let mut left_seed = false;
    let mut abandoned = false;
    let mut terminal = false;
    let mut conditional_denial = false;
    let mut transitions = 0;
    let limit = match case {
        Case::FixedStorage(limit) => limit,
        _ => 1200,
    };
    let conditional = case.conditional_cut(source);
    let first_history = replay
        .slots
        .free_for_hold(held)
        .ok_or_else(|| rejected(HISTORY))?;
    require(
        first_history.row == Default::default() && first_history.serial == 0,
        HISTORY,
    )?;

    for (index, event) in records.iter().enumerate() {
        work(1)?;
        require(!terminal && event.sequence == index as u64, EXTENT)?;
        match event.kind {
            5 if event.activation != 0 => {
                require(
                    !entry && transitions == 0 && replay.enter(event, source.hold),
                    ENTER,
                )?;
                entry = true;
                require(
                    replay.slots.free_for_hold(held) == Some(first_history),
                    HISTORY,
                )?;
            }
            6 if event.subject == SEED_ACTIVATION => {
                let disposition = event.payload1 >> 32;
                require(entry && !left_seed && replay.leave(event), TERMINAL)?;
                left_seed = true;
                abandoned = disposition == 3;
                if abandoned {
                    require(
                        transitions <= 10
                            && replay.slots.free_for_hold(held) == Some(first_history),
                        HISTORY,
                    )?;
                } else {
                    require(disposition == 1 && transitions == 12, RETURN)?;
                }
            }
            7 | 8 => {
                require(entry && !abandoned, EXTENT)?;
                let preceding = &records[..index];
                let (operation, activation, intent, reason) = match transitions {
                    0 | 2 => {
                        let ordinal = transitions / 2;
                        let field = source.fields[ordinal];
                        let color = [left, right][ordinal];
                        require(storage_passed(preceding, field.operation, limit), LITERAL)?;
                        (
                            field.operation,
                            SEED_ACTIVATION,
                            source.reserve(color, field.operation, SEED_ACTIVATION, 3),
                            LITERAL,
                        )
                    }
                    1 | 3 => {
                        let ordinal = transitions / 2;
                        let field = source.fields[ordinal];
                        require(event.payload0 == field.bits && event.payload1 == 0, LITERAL)?;
                        (
                            field.operation,
                            SEED_ACTIVATION,
                            Write {
                                slot: [left, right][ordinal],
                                partial: false,
                                mask: 0,
                                field_mutation: None,
                            },
                            LITERAL,
                        )
                    }
                    4 => {
                        require(
                            storage_passed(preceding, source.builder, limit),
                            CONSTRUCTOR,
                        )?;
                        (
                            source.builder,
                            SEED_ACTIVATION,
                            source.reserve(builder, source.builder, SEED_ACTIVATION, 4),
                            CONSTRUCTOR,
                        )
                    }
                    5 | 7 => {
                        let ordinal = (transitions - 5) / 2;
                        let field = source.fields[ordinal];
                        let color = [left, right][ordinal];
                        let read = replay
                            .slots
                            .observation(color)
                            .ok_or_else(|| rejected(CONSTRUCTOR))?;
                        let build = replay
                            .slots
                            .observation(builder)
                            .ok_or_else(|| rejected(CONSTRUCTOR))?;
                        let vacancy = records
                            .get(index + 1)
                            .ok_or_else(|| rejected(CONSTRUCTOR))?;
                        let child = ObservedChild {
                            operation: field.operation,
                            ordinal: ordinal as u16,
                            value: read,
                        };
                        work(preceding.len())?;
                        require(
                            observes_child(preceding, field, color)
                                && fa6_record_pair_matches(
                                    ordinal as u16,
                                    field.field,
                                    color,
                                    builder,
                                    child,
                                    read,
                                    build,
                                    event,
                                    vacancy,
                                ),
                            CONSTRUCTOR,
                        )?;
                        (
                            source.builder,
                            SEED_ACTIVATION,
                            Write {
                                slot: builder,
                                partial: true,
                                mask: [2, 3][ordinal],
                                field_mutation: None,
                            },
                            CONSTRUCTOR,
                        )
                    }
                    6 | 8 => {
                        let source_slot = [left, right][(transitions - 6) / 2];
                        (
                            source.builder,
                            SEED_ACTIVATION,
                            Vacate { slot: source_slot },
                            CONSTRUCTOR,
                        )
                    }
                    9 => {
                        require(
                            storage_passed(preceding, source.builder, limit),
                            CONSTRUCTOR,
                        )?;
                        (
                            source.builder,
                            SEED_ACTIVATION,
                            Write {
                                slot: builder,
                                partial: false,
                                mask: 3,
                                field_mutation: None,
                            },
                            CONSTRUCTOR,
                        )
                    }
                    10 => {
                        require(
                            storage_passed(preceding, source.hold.return_operation, limit)
                                && replay.slots.free_for_hold(held) == Some(first_history),
                            RETURN,
                        )?;
                        (
                            source.hold.return_operation,
                            ROOT_ACTIVATION,
                            source.reserve(held, source.hold.return_operation, ROOT_ACTIVATION, 6),
                            RETURN,
                        )
                    }
                    11 => (
                        source.hold.return_operation,
                        SEED_ACTIVATION,
                        Transfer {
                            source: builder,
                            destination: held,
                            move_value: true,
                        },
                        MOVE,
                    ),
                    12 => {
                        let prior = replay
                            .slots
                            .free_for_hold(local)
                            .ok_or_else(|| rejected(BINDING))?;
                        let returned = replay
                            .slots
                            .observation(held)
                            .ok_or_else(|| rejected(BINDING))?;
                        require(
                            left_seed
                                && local == builder
                                && storage_passed(preceding, source.initial_let, limit)
                                && prior.serial == 5
                                && prior.row.state == 4
                                && prior.row.subject == source.builder
                                && prior.row.role == 4
                                && prior.row.generation == FIRST_GENERATION
                                && prior.row.activation == SEED_ACTIVATION
                                && returned.state == 3
                                && returned.role == 6
                                && returned.generation == FIRST_GENERATION
                                && returned.subject == source.hold.call
                                && returned.activation == ROOT_ACTIVATION
                                && preceding.last().is_some_and(|cut| {
                                    (cut.payload0, cut.payload1) == (1152, 1200)
                                }),
                            BINDING,
                        )?;
                        (
                            source.initial_let,
                            ROOT_ACTIVATION,
                            source.reserve(local, source.initial_let, ROOT_ACTIVATION, 2),
                            BINDING,
                        )
                    }
                    13 => (
                        source.initial_let,
                        ROOT_ACTIVATION,
                        Transfer {
                            source: held,
                            destination: local,
                            move_value: true,
                        },
                        MOVE,
                    ),
                    _ => return Err(rejected(EXTENT)),
                };
                let owner = if matches!(transitions, 12 | 13) {
                    source.hold.caller
                } else {
                    source.hold.callee
                };
                require(
                    event.operation == operation
                        && event.activation == activation
                        && event.function == owner,
                    reason,
                )?;
                require(replay.slot(event, intent), reason)?;
                transitions += 1;
                if transitions <= 10 {
                    require(
                        replay.slots.free_for_hold(held) == Some(first_history),
                        HISTORY,
                    )?;
                }
            }
            13 if conditional.is_some() => {
                // Fixed ordinary storage 1199 fails the earlier staging cut.
                // This conditional prefix reaches a later publication.
                let (operation, activation, transitions_before, _) = conditional.unwrap();
                let earlier = &records[..index];
                require(
                    entry
                        && left_seed == (activation == ROOT_ACTIVATION)
                        && !abandoned
                        && transitions == transitions_before
                        && !conditional_denial
                        && event.operation == operation
                        && event.activation == activation
                        && event.subject == 4
                        && (event.payload0, event.payload1) == (1152, 1200)
                        && earlier.last().is_some_and(|cut| {
                            (cut.payload0, cut.payload1) == (event.payload0, event.payload1)
                        })
                        && storage_passed(earlier, operation, limit),
                    BINDING,
                )?;
                conditional_denial = true;
            }
            14 => {
                let stopped = match case {
                    Case::FixedStorage(_) | Case::ConditionalPrefix => {
                        (!entry || left_seed) && (abandoned || transitions == 0)
                    }
                    Case::RecordPublicationDenied | Case::SeedReturnDenied => {
                        conditional_denial && abandoned
                    }
                    Case::ResumedLetDenied => conditional_denial && transitions == 12,
                };
                require(stopped && replay.terminal(event), TERMINAL)?;
                terminal = true;
            }
            _ => (),
        }
    }
    if case == Case::ResumedLetDenied {
        let destination = replay
            .slots
            .free_for_hold(local)
            .ok_or_else(|| rejected(BINDING))?;
        let returned = replay
            .slots
            .observation(held)
            .ok_or_else(|| rejected(BINDING))?;
        return require(
            terminal
                && conditional_denial
                && transitions == 12
                && destination.row.state == 4
                && destination.row.role == 4
                && destination.row.subject == source.builder
                && destination.serial == 5
                && returned.state == 3
                && returned.role == 6
                && returned.subject == source.hold.call
                && returned.generation == FIRST_GENERATION
                && returned.mask == 3
                && replay.slots.row_serial[usize::from(held)] == 2
                && replay.slots.generations.len() == 4,
            BINDING,
        );
    }
    if matches!(case, Case::RecordPublicationDenied | Case::SeedReturnDenied) {
        let record = replay
            .slots
            .observation(builder)
            .ok_or_else(|| rejected(CONSTRUCTOR))?;
        let expected_state = if case == Case::RecordPublicationDenied {
            2
        } else {
            3
        };
        return require(
            terminal
                && conditional_denial
                && abandoned
                && record.state == expected_state
                && record.role == 4
                && record.subject == source.builder
                && record.activation == SEED_ACTIVATION
                && record.generation == FIRST_GENERATION
                && record.mask == 3
                && record.payload0 == source.fields[1].bits
                && record.payload1 == source.fields[0].bits
                && replay.slots.free_for_hold(held) == Some(first_history)
                && replay.slots.generations.len() == 3,
            CONSTRUCTOR,
        );
    }
    if terminal {
        return require(
            replay.slots.free_for_hold(held) == Some(first_history),
            HISTORY,
        );
    }
    require(
        entry && left_seed && !abandoned && transitions == 14,
        EXTENT,
    )?;
    let destination = replay
        .slots
        .observation(local)
        .ok_or_else(|| rejected(BINDING))?;
    let moved = replay
        .slots
        .observation(held)
        .ok_or_else(|| rejected(MOVE))?;
    require(
        destination.state == 3
            && destination.role == 2
            && destination.owner == source.hold.caller
            && destination.subject == source.local_subject
            && destination.activation == ROOT_ACTIVATION
            && destination.generation == FIRST_GENERATION
            && destination.nominal == STATE
            && destination.mask == 3
            && destination.payload0 == source.fields[1].bits
            && destination.payload1 == source.fields[0].bits
            && moved.state == 4
            && moved.role == 6
            && moved.subject == source.hold.call
            && moved.generation == FIRST_GENERATION
            && replay.slots.row_serial[usize::from(local)] == 7
            && replay.slots.row_serial[usize::from(held)] == 3
            && replay.slots.generations.len() == 5,
        BINDING,
    )
}

pub(in crate::execution::native) fn colors(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<[u16; 5], ExecutionError> {
    Ok(Source::derive(plan, retained)?.colors)
}

/// Companion to the seed seam chronology validator. Its caller must
/// independently establish admitted limits and validate the entire sequence,
/// including all non-slot, work, and activation records.
pub(in crate::execution::native) fn check_rows(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
    storage_limit: u64,
    records: &[N1EventV1],
) -> Result<(), ExecutionError> {
    replay(
        &Source::derive(plan, retained)?,
        Case::FixedStorage(storage_limit),
        records,
    )
}

const ORDER: &str = "N1 compute seed event order before hold replay";
const NOMINAL: (u64, u32, u32, u64) = (8, 2, 2, 1200);

pub(in crate::execution::native) fn check_accounted(
    source: &SeedHoldSource,
    plan: &NativePlanV1<'_>,
    seed_geometry: &[GeometryCut],
    budget: &Budget<'_, '_, '_>,
    attempt: &Attempt<'_>,
) -> Result<(), ExecutionError> {
    budget.require_attempt(attempt)?;
    budget.work(1)?;
    if !std::ptr::eq(source.executable, plan.executable) || plan.root != ROOT {
        return Err(rejected(SOURCE));
    }
    let shape = budget.boxed(compute_seed_event_order::Shape::from_checked_source(
        plan, budget,
    )?)?;
    compute_seed_event_order::check_paths_accounted(
        plan,
        &shape,
        seed_geometry,
        source.colors,
        budget,
        attempt,
        |rows, limit, failure| {
            budget.work(1)?;
            let mut case = Case::FixedStorage(limit);
            if let Some((operation, template_index)) = failure {
                case = Case::ConditionalPrefix;
                for candidate in [
                    Case::RecordPublicationDenied,
                    Case::SeedReturnDenied,
                    Case::ResumedLetDenied,
                ] {
                    budget.work(1)?;
                    if candidate
                        .conditional_cut(source)
                        .is_some_and(|(op, _, _, index)| (op, index) == (operation, template_index))
                    {
                        case = candidate;
                        break;
                    }
                }
            }
            // SAFETY: the generation ledger, slot replay and hold monitor
            // are all dropped before the scope can release their bytes.
            unsafe {
                attempt.with_temporary_scope(|cleanup| {
                    let work = |units| budget.work(units);
                    let charge = |units| work(units).is_ok();
                    let mut generations = Vec::new();
                    cleanup.reserve_allocation(1)?;
                    attempt.reserve_vec(&mut generations, source.colors.len(), cleanup)?;
                    budget.work(3 * crate::execution::native::carrier::SLOT_CAPACITY)?;
                    cleanup.reserve_allocation(1)?;
                    let mut slots = attempt.try_box(
                        SlotReplay::from_generations(generations, 0, 0, 0, Some(&charge)),
                        cleanup,
                    )?;
                    cleanup.reserve_allocation(1)?;
                    let monitor = CallHoldReplay::new(ROOT_ACTIVATION, &mut slots);
                    budget.work(0)?;
                    let mut monitor =
                        attempt.try_box(monitor.ok_or_else(|| rejected(HISTORY))?, cleanup)?;
                    let checked = replay_with(source, case, rows, &mut monitor, &work);
                    budget.work(0)?;
                    checked
                })
            }
        },
    )
}

/// Exercise both independent checks on the exact same pre-emission rows.
/// These prefixes cover all reachable first failures under one changed
/// fixed limit. Admitted limits that admit the seam use the same prefix.
pub(in crate::execution::native) fn check(
    plan: &NativePlanV1<'_>,
    retained: &Contract<'_>,
) -> Result<(), ExecutionError> {
    let source = Source::derive(plan, retained)?;
    let check_case = |limits: (u64, u32, u32, u64)| {
        let rows = compute_seed_event_order::propose(plan, retained, limits, source.colors)
            .ok_or_else(|| rejected(ORDER))?;
        require(
            compute_seed_event_order::check_rows(plan, retained, limits, source.colors, &rows),
            ORDER,
        )?;
        replay(&source, Case::FixedStorage(limits.3), &rows)
    };
    check_case(NOMINAL)?;
    check_case((NOMINAL.0, 1, NOMINAL.2, NOMINAL.3))?;
    check_case((NOMINAL.0, NOMINAL.1, 1, NOMINAL.3))?;
    for fuel in 1..NOMINAL.0 {
        check_case((fuel, NOMINAL.1, NOMINAL.2, NOMINAL.3))?;
    }
    let geometry =
        compute_plan::seed_initialization_geometry(plan).map_err(|_| rejected(SOURCE))?;
    let mut high = 0;
    for cut in geometry.rows() {
        if cut.prospective_bytes > high {
            high = cut.prospective_bytes;
            check_case((NOMINAL.0, NOMINAL.1, NOMINAL.2, high - 1))?;
        }
    }
    for case in [
        Case::RecordPublicationDenied,
        Case::SeedReturnDenied,
        Case::ResumedLetDenied,
    ] {
        let (operation, _, _, cut_template_index) = case
            .conditional_cut(&source)
            .ok_or_else(|| rejected(ORDER))?;
        let rows = compute_seed_event_order::propose_conditional(
            plan,
            retained,
            source.colors,
            operation,
            cut_template_index,
        )
        .ok_or_else(|| rejected(ORDER))?;
        replay(&source, case, &rows)?;
    }

    Ok(())
}

#[test]
fn initial_seed_hold_replays_local_generations_and_rejects_history_changes() {
    use crate::execution::native::{admit, fixture::Fixture, plan};

    let fixture = Fixture::prepare(Fixture::frozen_bytes()).unwrap();
    let root = fixture.executable().entry("compute").unwrap();
    let retained = admit::admit(&fixture, root).unwrap();
    let plan = plan::lower(&fixture, &retained).unwrap();
    let source = Source::derive(&plan, &retained).unwrap();
    check(&plan, &retained).unwrap();
    assert_eq!(source.colors, [0, 1, 0, 2, 3]);
    let nominal =
        compute_seed_event_order::propose(&plan, &retained, NOMINAL, source.colors).unwrap();
    let stopped =
        compute_seed_event_order::propose(&plan, &retained, (8, 2, 2, 1199), source.colors)
            .unwrap();
    replay(&source, Case::FixedStorage(NOMINAL.3), &nominal).unwrap();
    replay(&source, Case::FixedStorage(1199), &stopped).unwrap();
    let denied = stopped.iter().find(|event| event.kind == 13).unwrap();
    assert_eq!(
        (denied.operation, denied.payload0, denied.payload1),
        (source.builder, 1152, 1200)
    );
    eprintln!(
        "seed hold proposal replay: {} nominal rows, {} storage-1199 rows, colors {:?}; LOCAL semantic generation 1 on builder's transferred row",
        nominal.len(), stopped.len(), source.colors,
    );

    let reject = |where_at: usize, transform: fn(&mut N1EventV1), expected: &'static str| {
        let mut changed = nominal.clone();
        transform(&mut changed[where_at]);
        let error = replay(&source, Case::FixedStorage(NOMINAL.3), &changed).unwrap_err();
        assert_eq!(error.kind, crate::execution::ErrorKind::Integrity(expected));
    };
    let at = |operation, kind, action| {
        nominal
            .iter()
            .position(|event| {
                event.operation == operation
                    && event.kind == kind
                    && (kind != 7 || event.subject >> 16 == action)
            })
            .unwrap()
    };
    let enter = at(source.hold.entry, 5, 0);
    reject(enter, |event| event.payload1 ^= 1 << 48, ENTER);
    let child = at(source.fields[0].operation, 7, 1);
    reject(
        child,
        |event| event.subject = (event.subject & 0xffff_0000) | 1,
        LITERAL,
    );
    let partial = at(source.builder, 7, 2);
    reject(partial, |event| event.payload1 ^= 1, CONSTRUCTOR);
    let conversion = at(source.hold.return_operation, 7, 1);
    reject(conversion, |event| event.payload0 += 1, RETURN);
    reject(conversion, |event| event.activation += 1, RETURN);
    let destination = at(source.initial_let, 7, 1);
    reject(destination, |event| event.payload0 += 1, BINDING);
    reject(destination - 1, |event| event.operation += 1, BINDING);
    reject(
        at(source.initial_let, 8, 0),
        |event| event.payload1 ^= 3 << 32,
        MOVE,
    );

    for case in [
        Case::RecordPublicationDenied,
        Case::SeedReturnDenied,
        Case::ResumedLetDenied,
    ] {
        let (operation, _, _, index) = case.conditional_cut(&source).unwrap();
        let mut rows = compute_seed_event_order::propose_conditional(
            &plan,
            &retained,
            source.colors,
            operation,
            index,
        )
        .unwrap();
        replay(&source, case, &rows).unwrap();
        let fail = rows.iter().position(|event| event.kind == 13).unwrap();
        let fake = if case == Case::ResumedLetDenied {
            destination
        } else {
            conversion
        };
        rows.insert(fail + 1, nominal[fake]);
        for (index, event) in rows.iter_mut().enumerate() {
            event.sequence = index as u64;
        }
        assert!(replay(&source, case, &rows).is_err());
    }
    eprintln!("seed hold conditional denials: partial builder, available builder, and returned CallResult remain in their respective custody");
}
