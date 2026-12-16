// Private diagnostic comparison of the original fixture paths. The inputs
// have already passed source and ordinary-capture checks in one attempt.
// These rows carry no N1 view seal and cannot authorize replay or admission.

use super::{
    fixture_wide_controls::{
        check_nominal_wide_trap, check_wide_seed, WideObservation, WideOutcome,
    },
    lower_accounted_with, CandidateFault, ExecutionError, Fixture, FunctionId, Request, STORAGE,
};
use crate::{
    execution::{
        contract::{self, Contract, Role},
        native::{
            accounted_machine_next::NextGate,
            admit::admit_accounted,
            interpreter_ordered_cuts::{
                check_fixture_nominal_compute, check_fixture_nominal_trap,
                NominalFixtureObservation,
            },
            interpreter_short_cuts,
        },
        ErrorKind, RuntimeValue,
    },
    hir::RangeTypeId,
    lexer::Span,
};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct OrderedCut {
    pub(super) operation: u32,
    pub(super) ordinal: u32,
    pub(super) kind: NextGate,
    pub(super) before: u64,
    pub(super) prospective: u64,
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Returned(RuntimeValue),
    RangeTrap {
        ty: RangeTypeId,
        min: i64,
        max: i64,
        computed: i128,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Coverage {
    FrozenRoot,
    OrdinaryCompanion,
}

#[derive(Debug)]
struct Endpoint {
    outcome: Outcome,
    fuel: u64,
    storage: usize,
    peak: usize,
    selected: usize,
    live: (usize, usize, usize),
    retained: Option<(i64, i64)>,
}

impl Endpoint {
    fn observed(value: NominalFixtureObservation) -> Result<Self, ExecutionError> {
        let outcome = match value.outcome {
            Ok(value) => Outcome::Returned(value),
            Err(error) => match error.kind {
                ErrorKind::RangeTrap {
                    ty,
                    min,
                    max,
                    computed,
                } => Outcome::RangeTrap {
                    ty,
                    min,
                    max,
                    computed,
                },
                _ => return Err(error),
            },
        };
        Ok(Self {
            outcome,
            fuel: value.fuel,
            storage: value.storage,
            peak: value.peak_storage,
            selected: value.selected_tasks,
            live: (value.frames, value.pending_tasks, value.values),
            retained: value.retained_state,
        })
    }

    fn wide(value: WideObservation) -> (Self, Vec<OrderedCut>) {
        let outcome = match value.outcome {
            WideOutcome::Returned { ty, value } => {
                Outcome::Returned(RuntimeValue::Range(crate::execution::RangeValue {
                    ty,
                    value,
                }))
            }
            WideOutcome::RangeTrap {
                ty,
                min,
                max,
                computed,
            } => Outcome::RangeTrap {
                ty,
                min,
                max,
                computed,
            },
        };
        (
            Self {
                outcome,
                fuel: value.fuel,
                storage: value.storage,
                peak: value.peak_storage,
                selected: value.selected_tasks,
                live: (value.frames, value.pending_tasks, value.values),
                retained: None,
            },
            value.cuts,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SourceRole {
    Entry,
    Statement,
    Terminator,
    Expression,
}

#[derive(Debug)]
struct OriginalOperation {
    function: FunctionId,
    role: SourceRole,
    span: Span,
}

fn require(condition: bool) -> Result<(), ExecutionError> {
    if condition {
        Ok(())
    } else {
        Err(ExecutionError::integrity(
            "N1 fixture diagnostic comparison",
        ))
    }
}

fn operations(contract: &Contract<'_>) -> Result<Vec<OriginalOperation>, ExecutionError> {
    let mut operations = Vec::new();
    for (position, &function) in contract.functions().iter().enumerate() {
        let mut sites = contract
            .sites()
            .iter()
            .filter(|site| site.function == function)
            .peekable();
        let first = sites
            .peek()
            .ok_or_else(|| ExecutionError::integrity("N1 empty fixture closure member"))?;
        require(operations.len() == first.ordinal + position)?;
        let original = contract.executable.function(function)?;
        let declaration = contract
            .executable
            .program
            .function(original.function())
            .as_ordinary()
            .ok_or_else(|| ExecutionError::integrity("N1 fixture ordinary closure"))?;
        operations.push(OriginalOperation {
            function,
            role: SourceRole::Entry,
            span: declaration.span,
        });
        for site in sites {
            require(operations.len() == site.ordinal + position + 1)?;
            let role = match site.role {
                Role::Statement => SourceRole::Statement,
                Role::Terminator => SourceRole::Terminator,
                Role::Expression => SourceRole::Expression,
            };
            operations.push(OriginalOperation {
                function,
                role,
                span: site.origin,
            });
        }
    }
    Ok(operations)
}

struct RootView {
    name: &'static str,
    root: FunctionId,
    coverage: Coverage,
    operations: Vec<OriginalOperation>,
    cuts: Vec<OrderedCut>,
    endpoint: Endpoint,
}

impl RootView {
    fn checked(
        name: &'static str,
        contract: &Contract<'_>,
        coverage: Coverage,
        endpoint: Endpoint,
        cuts: Vec<OrderedCut>,
    ) -> Result<Self, ExecutionError> {
        let source = operations(contract)?;
        let mut reached = Vec::new();
        for cut in &cuts {
            require((cut.operation as usize) < source.len())?;
            let owner = &source[cut.operation as usize];
            match cut.kind {
                NextGate::Fuel => {
                    require(
                        cut.ordinal as usize == reached.len()
                            && cut.before == u64::from(cut.ordinal)
                            && cut.prospective == cut.before + contract.schema().fuel_unit(),
                    )?;
                    reached.push(cut.operation);
                }
                NextGate::CallDepth => {
                    require(owner.role == SourceRole::Entry && cut.prospective == cut.before + 1)?;
                }
                NextGate::ExpressionDepth => {
                    require(
                        owner.role == SourceRole::Expression && cut.prospective == cut.before + 1,
                    )?;
                }
                NextGate::Storage => {
                    require(
                        cut.prospective >= cut.before && cut.prospective <= endpoint.peak as u64,
                    )?;
                }
            }
            require(reached.get(cut.ordinal as usize) == Some(&cut.operation))?;
        }
        require(
            reached.len() as u64 == endpoint.fuel
                && endpoint.storage <= endpoint.peak
                && !cuts.is_empty()
                && source.first().is_some_and(|entry| {
                    entry.function == contract.entry() && entry.role == SourceRole::Entry
                }),
        )?;
        Ok(Self {
            name,
            root: contract.entry(),
            coverage,
            operations: source,
            cuts,
            endpoint,
        })
    }
}

fn frozen_root(name: &'static str) -> Result<RootView, ExecutionError> {
    let fixture = Fixture::prepare(Fixture::frozen_bytes())?;
    let root = fixture.executable().entry(name)?;
    let retained = Request::new(fixture, root)?;
    let attempt = retained.begin_attempt(5_000_000, STORAGE)?;
    let view = {
        let admitted = admit_accounted(&attempt)?;
        let mut checked = None;
        lower_accounted_with(&admitted, |fault| {
            if !matches!(
                (&fault, name),
                (CandidateFault::CheckedComputeCuts(_), "compute")
                    | (CandidateFault::CheckedTrapCuts(_), "trap")
                    | (CandidateFault::CheckedShortCuts(_), "short")
                    | (CandidateFault::CheckedWideCuts(_), "wide_trap")
            ) {
                return;
            }
            let project = || -> Result<(Endpoint, Vec<OrderedCut>), ExecutionError> {
                match fault {
                    CandidateFault::CheckedComputeCuts(rows) if name == "compute" => Ok((
                        Endpoint::observed(check_fixture_nominal_compute(&admitted, rows)?)?,
                        rows.iter()
                            .map(|row| OrderedCut {
                                operation: row.operation,
                                ordinal: row.occurrence,
                                kind: row.kind,
                                before: row.before,
                                prospective: row.prospective,
                            })
                            .collect(),
                    )),
                    CandidateFault::CheckedTrapCuts(ledger) if name == "trap" => Ok((
                        Endpoint::observed(check_fixture_nominal_trap(&admitted, ledger)?)?,
                        ledger
                            .rows
                            .iter()
                            .map(|row| OrderedCut {
                                operation: row.operation,
                                ordinal: row.ordinal,
                                kind: row.kind,
                                before: row.before,
                                prospective: row.prospective,
                            })
                            .collect(),
                    )),
                    CandidateFault::CheckedShortCuts(rows) if name == "short" => {
                        let ordinary = interpreter_short_cuts::check_nominal(&admitted, rows)?;
                        require(
                            ordinary.cuts == rows.len()
                                && ordinary.selected_tasks == ordinary.enqueued_tasks,
                        )?;
                        Ok((
                            Endpoint {
                                outcome: Outcome::Returned(RuntimeValue::Bool(ordinary.value)),
                                fuel: ordinary.fuel,
                                storage: ordinary.final_storage,
                                peak: ordinary.peak_storage,
                                selected: ordinary.selected_tasks,
                                live: (0, 0, 0),
                                retained: None,
                            },
                            rows.iter()
                                .map(|row| OrderedCut {
                                    operation: row.owner.operation,
                                    ordinal: row.owner.ordinal,
                                    kind: row.kind,
                                    before: row.before,
                                    prospective: row.prospective,
                                })
                                .collect(),
                        ))
                    }
                    CandidateFault::CheckedWideCuts(ledger) if name == "wide_trap" => {
                        Ok(Endpoint::wide(check_nominal_wide_trap(&admitted, ledger)?))
                    }
                    _ => return Err(ExecutionError::integrity("N1 unrelated fixture evidence")),
                }
            };
            let result = project().and_then(|(endpoint, cuts)| {
                require(checked.is_none())?;
                RootView::checked(
                    name,
                    admitted.contract(),
                    Coverage::FrozenRoot,
                    endpoint,
                    cuts,
                )
            });
            match result {
                Ok(view) => checked = Some(view),
                Err(error) => {
                    attempt.fail(error);
                }
            }
        })?;
        checked
            .ok_or_else(|| attempt.fail(ExecutionError::integrity("N1 missing fixture evidence")))?
    };
    attempt.finish_closed()?;
    require(retained.attempt_storage_snapshot().0 == 0)?;
    Ok(view)
}

fn standalone_wide_seed() -> Result<RootView, ExecutionError> {
    let fixture = Fixture::prepare(Fixture::frozen_bytes())?;
    let executable = fixture.executable();
    let root = executable.entry("wide_seed")?;
    let (endpoint, cuts) = Endpoint::wide(check_wide_seed(&fixture)?);
    let contract = Contract::extract(executable, root, contract::Limits::default())?;
    RootView::checked(
        "wide_seed",
        &contract,
        Coverage::OrdinaryCompanion,
        endpoint,
        cuts,
    )
}

/// Re-run the ordinary and diagnostic nominal routes with their original
/// contracts. Only the four FC6 roots are prerequisites of the matrix.
pub(super) fn check_frozen_nominal_paths() -> Result<(), ExecutionError> {
    for (name, function, cut_count, fuel) in [
        ("compute", 2, 4258, 1675),
        ("trap", 3, 52, 18),
        ("short", 4, 14, 4),
        ("wide_trap", 6, 24, 8),
    ] {
        let checked = frozen_root(name)?;
        require(
            (checked.root.0, checked.cuts.len(), checked.endpoint.fuel)
                == (function, cut_count, fuel),
        )?;
    }
    Ok(())
}

#[test]
fn fixture_roots_nominal_view_reconciles_all_original_paths() {
    let views = [
        frozen_root("compute").expect("compute fixture route"),
        frozen_root("trap").expect("trap fixture route"),
        frozen_root("short").expect("short fixture route"),
        standalone_wide_seed().expect("wide_seed ordinary companion"),
        frozen_root("wide_trap").expect("wide_trap fixture route"),
    ];
    let mut receipt = String::from(
        "fixture nominal endpoints begin\nroot\tfunction\tcoverage\tfuel\tstorage\tpeak\tselected\tlive_frame_task_value\tretained_owner_x_left\toutcome\n",
    );
    for (view, (root, coverage, cuts, fuel)) in views.iter().zip([
        (2, Coverage::FrozenRoot, 4258, 1675),
        (3, Coverage::FrozenRoot, 52, 18),
        (4, Coverage::FrozenRoot, 14, 4),
        (5, Coverage::OrdinaryCompanion, 10, 3),
        (6, Coverage::FrozenRoot, 24, 8),
    ]) {
        let end = &view.endpoint;
        assert_eq!(
            (view.root.0, view.coverage, view.cuts.len(), end.fuel),
            (root, coverage, cuts, fuel)
        );
        writeln!(
            receipt,
            "{}\t{}\t{:?}\t{}\t{}\t{}\t{}\t{:?}\t{:?}\t{:?}",
            view.name,
            view.root.0,
            view.coverage,
            end.fuel,
            end.storage,
            end.peak,
            end.selected,
            end.live,
            end.retained,
            end.outcome,
        )
        .unwrap();
    }
    receipt.push_str("fixture nominal endpoints end\nfixture nominal cuts begin\nroot\tindex\toperation\tordinal\tkind\tbefore\tprospective\tfunction\trole\tsource_start\tsource_end\n");
    for view in &views {
        for (index, cut) in view.cuts.iter().enumerate() {
            let op = &view.operations[cut.operation as usize];
            writeln!(
                receipt,
                "{}\t{}\t{}\t{}\t{:?}\t{}\t{}\t{}\t{:?}\t{}\t{}",
                view.name,
                index,
                cut.operation,
                cut.ordinal,
                cut.kind,
                cut.before,
                cut.prospective,
                op.function.0,
                op.role,
                op.span.start,
                op.span.end,
            )
            .unwrap();
        }
    }
    receipt.push_str("fixture nominal cuts end\n");
    eprint!("{receipt}");
}
