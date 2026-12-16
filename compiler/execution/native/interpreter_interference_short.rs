//! Source-only interference for the deliberately malformed `short` RHS.
//!
//! This witness ends at the first trapping subtraction. The evidence for
//! lawful `short` still requires that the RHS was never selected.

use super::{
    interference_graph::{self, Change, Generation, Key, Relation},
    Original, ProjectionBudget, Role,
};
use crate::{
    ast::BinaryOp,
    execution::ExecutionError,
    hir::{ExprKind, ExprType, FunctionId, ParameterType, TypedExpr, ValueType},
    mir::{BasicBlockId, Terminator},
};

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 source-only short RHS interference")
}

fn expression_key(
    original: &Original<'_, '_, '_>,
    function: FunctionId,
    block: BasicBlockId,
    candidate: &TypedExpr,
) -> Result<Key, ExecutionError> {
    let site = original.ordinal(original.expression_ordinal(candidate)?)?;
    if (
        site.function,
        site.block,
        site.statement,
        site.role,
        site.origin,
    ) != (function, block, 0, Role::Expression, candidate.span)
        || !std::ptr::eq(original.expression(site.ordinal)?, candidate)
    {
        return Err(invalid());
    }
    Ok(Key {
        operation: original.site(site, 1)?.operation,
        subsite: 0,
    })
}

fn return_body<'a>(
    original: &Original<'_, 'a, '_>,
    function: FunctionId,
) -> Result<(BasicBlockId, &'a TypedExpr), ExecutionError> {
    let executable = original.admitted.contract().executable;
    let body = executable.function_with_work(function, || original.work(1))?;
    let entry = body.entry();
    let block = original.body(function, entry)?;
    original.work(2)?;
    if body.blocks().len() != 1 || !block.statements().is_empty() {
        return Err(invalid());
    }
    let Terminator::Return { value } = block.terminator() else {
        return Err(invalid());
    };
    Ok((entry, value))
}

struct Witness {
    control: Generation,
    argument: Generation,
    hold: Generation,
    parameter: Generation,
    left: Generation,
    right: Generation,
    trap: Generation,
}

fn source(original: &Original<'_, '_, '_>) -> Result<Witness, ExecutionError> {
    let contract = original.admitted.contract();
    let root = contract.entry();
    original.work(3)?;
    if root != FunctionId(4) || original.admitted.attempt().root() != root {
        return Err(invalid());
    }
    let (root_block, and) = return_body(original, root)?;
    original.work(1)?;
    let ExprKind::Binary {
        op: BinaryOp::And,
        left: control,
        right: equality,
    } = &and.kind
    else {
        return Err(invalid());
    };
    original.work(2)?;
    let ExprKind::Binary {
        op: BinaryOp::Equal,
        left: call,
        right: zero,
    } = &equality.kind
    else {
        return Err(invalid());
    };
    original.work(2)?;
    let ExprKind::Call {
        function,
        arguments,
    } = &call.kind
    else {
        return Err(invalid());
    };
    let [argument] = arguments.as_slice() else {
        return Err(invalid());
    };
    let callee = *function;
    original.work(8)?;
    if callee != FunctionId(1)
        || contract.functions() != [root, callee]
        || !matches!(control.kind, ExprKind::BoolLiteral(false))
        || !matches!(zero.kind, ExprKind::IntegerLiteral(0))
        || [and.ty, control.ty, equality.ty] != [ExprType::Bool; 3]
        || zero.ty != ExprType::IntegerLiteral
    {
        return Err(invalid());
    }
    let (callee_block, subtraction) = return_body(original, callee)?;
    original.work(2)?;
    let ExprKind::Binary {
        op: BinaryOp::Subtract,
        left,
        right,
    } = &subtraction.kind
    else {
        return Err(invalid());
    };
    let (ExprKind::Parameter(parameter), ExprKind::IntegerLiteral(raw)) = (&left.kind, &right.kind)
    else {
        return Err(invalid());
    };
    let (ExprKind::FormedRangeLiteral(value), ExprType::Range(range)) = (&argument.kind, call.ty)
    else {
        return Err(invalid());
    };
    original.work(10)?;
    let program = &contract.executable.program;
    let declaration = program
        .functions()
        .get(callee.0)
        .and_then(|function| function.as_ordinary())
        .ok_or_else(invalid)?;
    let parameter_declaration = program.parameters().get(parameter.0).ok_or_else(invalid)?;
    let word = program.ranges().get(range.0).ok_or_else(invalid)?;
    let trapped = i128::from(*value)
        .checked_sub(i128::from(*raw))
        .ok_or_else(invalid)?;
    if declaration.id != callee
        || declaration.parameters.as_slice() != [*parameter]
        || declaration.return_type != Some(ValueType::Range(range))
        || (
            parameter_declaration.id,
            parameter_declaration.function,
            parameter_declaration.ty,
        ) != (
            *parameter,
            callee,
            ParameterType::Value(ValueType::Range(range)),
        )
        || argument.ty != call.ty
        || left.ty != call.ty
        || subtraction.ty != call.ty
        || right.ty != ExprType::IntegerLiteral
        || (word.id, word.min, word.max) != (range, 0, 1000)
        || (*value, *raw, trapped) != (999, -3, 1002)
        || !(word.min..=word.max).contains(value)
        || (i128::from(word.min)..=i128::from(word.max)).contains(&trapped)
    {
        return Err(invalid());
    }

    let and = expression_key(original, root, root_block, and)?;
    let control = expression_key(original, root, root_block, control)?;
    let equality = expression_key(original, root, root_block, equality)?;
    let call = expression_key(original, root, root_block, call)?;
    let argument = expression_key(original, root, root_block, argument)?;
    let zero = expression_key(original, root, root_block, zero)?;
    let subtraction = expression_key(original, callee, callee_block, subtraction)?;
    let left = expression_key(original, callee, callee_block, left)?;
    let right = expression_key(original, callee, callee_block, right)?;
    let root_entry = original.entry(root, 1)?.operation;
    let callee_entry = original.entry(callee, 1)?.operation;
    let sites = contract.sites();
    original.work(13)?;
    let [root_ret, _, _, _, _, _, _, callee_ret, _, _, _] = sites else {
        return Err(invalid());
    };
    if (
        root_ret.function,
        root_ret.block,
        root_ret.statement,
        root_ret.role,
    ) != (root, root_block, 0, Role::Terminator)
        || (
            callee_ret.function,
            callee_ret.block,
            callee_ret.statement,
            callee_ret.role,
        ) != (callee, callee_block, 0, Role::Terminator)
    {
        return Err(invalid());
    }
    let root_return = original.site(*root_ret, 1)?.operation;
    let callee_return = original.site(*callee_ret, 1)?.operation;
    if [
        root_entry,
        root_return,
        and.operation,
        control.operation,
        equality.operation,
        call.operation,
        argument.operation,
        zero.operation,
        callee_entry,
        callee_return,
        subtraction.operation,
        left.operation,
        right.operation,
    ]
    .into_iter()
    .zip(0..13)
    .any(|(operation, expected)| operation != expected)
    {
        return Err(invalid());
    }

    // Frame IDs and selection numbers name this source-only ordered path.
    // Equality's unreached right child receives no dynamic identity. The
    // held color belongs to Call and the widened value to Subtract.
    let value = |site, frame, selected| Generation {
        site,
        frame,
        selected,
        incarnation: 1,
    };
    Ok(Witness {
        control: value(control, 1, 3),
        argument: value(argument, 1, 6),
        hold: Generation {
            site: call,
            frame: 1,
            selected: 5,
            incarnation: 0,
        },
        parameter: value(
            Key {
                operation: callee_entry,
                subsite: 0,
            },
            2,
            7,
        ),
        left: value(left, 2, 10),
        right: value(right, 2, 11),
        trap: value(
            Key {
                subsite: 1,
                ..subtraction
            },
            2,
            9,
        ),
    })
}

fn check_witness(
    original: &Original<'_, '_, '_>,
    witness: &Witness,
    changes: &[Change],
    retained: &[Generation],
) -> Result<(), ExecutionError> {
    // EV2 §§2–3: branch control vacates before the faulted RHS;
    // parameter Copy overlaps its source; trap reserve precedes both
    // operand vacancies. FA7-R1 §§3,5: the entry hold overlaps the Copy
    // and ends by abandonment, leaving the two retained carrier values.
    let lifetimes = [
        (witness.control, 0, Some(1)),
        (witness.argument, 2, Some(5)),
        (witness.hold, 3, Some(11)),
        (witness.parameter, 4, None),
        (witness.left, 6, Some(10)),
        (witness.right, 7, Some(9)),
        (witness.trap, 8, None),
    ];
    // Close the crossing between the widened reserve and the two operand
    // vacancies by checking their exact endpoints, including the retained set.
    if changes.len() != 12 || retained.len() != 2 {
        return Err(invalid());
    }
    for (generation, start, end) in lifetimes {
        original.work(3)?;
        if changes.get(start) != Some(&Change::Begin(generation)) {
            return Err(invalid());
        }
        if let Some(end) = end {
            if changes.get(end) != Some(&Change::End(generation)) {
                return Err(invalid());
            }
        } else if !retained.contains(&generation) {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) fn forced(
    original: &Original<'_, '_, '_>,
    budget: &mut ProjectionBudget,
    controls: bool,
) -> Result<Relation, ExecutionError> {
    budget.charge((
        0,
        2 * std::mem::size_of::<[Change; 12]>()
            + std::mem::size_of::<Witness>()
            + std::mem::size_of::<[Generation; 2]>()
            + std::mem::size_of::<[(Generation, usize, Option<usize>); 7]>(),
    ))?;
    let witness = source(original)?;
    use Change::{Begin, End};
    let changes = [
        Begin(witness.control),
        End(witness.control),
        Begin(witness.argument),
        Begin(witness.hold),
        Begin(witness.parameter),
        End(witness.argument),
        Begin(witness.left),
        Begin(witness.right),
        Begin(witness.trap),
        End(witness.right),
        End(witness.left),
        End(witness.hold),
    ];
    let retained = [witness.parameter, witness.trap];
    check_witness(original, &witness, &changes, &retained)?;
    if controls {
        let mut wrong = changes;
        wrong.swap(8, 9);
        reject(check_witness(original, &witness, &wrong, &retained))?;
        wrong = changes;
        wrong[11] = Change::Convert(
            witness.hold,
            Generation {
                incarnation: 1,
                ..witness.hold
            },
        );
        reject(check_witness(original, &witness, &wrong, &retained))?;
        wrong = changes;
        wrong[6] = Begin(Generation {
            frame: witness.argument.frame,
            ..witness.left
        });
        reject(check_witness(original, &witness, &wrong, &retained))?;
        reject(check_witness(original, &witness, &changes[..11], &retained))?;
        reject(check_witness(
            original,
            &witness,
            &changes,
            &[witness.trap; 2],
        ))?;
    }
    let relation = interference_graph::check(original, budget, &changes, &retained, controls)?;
    // Six carrier generations, one exclusive hold, and no successful result.
    original.work(7)?;
    if relation.summary() != (7, 12, 7, 5) {
        return Err(invalid());
    }
    Ok(relation)
}

fn reject(result: Result<(), ExecutionError>) -> Result<(), ExecutionError> {
    match result {
        Err(error) if error == invalid() => Ok(()),
        Err(error) => Err(error),
        Ok(()) => Err(invalid()),
    }
}
