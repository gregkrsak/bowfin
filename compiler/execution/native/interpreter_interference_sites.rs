//! Abstract row identities in canonical original-MIR operation order.

use super::{interference_graph::Key, Original, Owner, ProjectionBudget, Role};
use crate::{
    ast::BinaryOp,
    execution::ExecutionError,
    hir::{ExprKind, ExprType, FunctionId},
    mir::{Statement, Terminator},
};

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 interference source sites")
}

pub(super) fn key(owner: Owner, subsite: u8) -> Key {
    Key {
        operation: owner.operation,
        subsite,
    }
}

fn append(sites: &mut Vec<Key>, site: Key) -> Result<(), ExecutionError> {
    if sites.len() == sites.capacity() || sites.last().is_some_and(|last| *last >= site) {
        return Err(invalid());
    }
    sites.push(site);
    Ok(())
}

pub(super) fn sites(
    original: &Original<'_, '_, '_>,
    budget: &mut ProjectionBudget,
) -> Result<Vec<Key>, ExecutionError> {
    let contract = original.admitted.contract();
    let root = contract.entry();
    // Bound storage before walking the Contract. The counts also check the
    // exact fixed FC6 closures independently of observed generations.
    let (count, trapping_function) = match root {
        FunctionId(2) => (27, None),
        FunctionId(3) => (14, Some(FunctionId(1))),
        FunctionId(4) => (12, Some(FunctionId(1))),
        FunctionId(6) => (6, Some(root)),
        _ => return Err(invalid()),
    };
    let mut sites = budget.buffer(count)?;
    let mut source = contract.sites().iter().copied().peekable();
    let mut widened = false;
    for &function in contract.functions() {
        original.work(1)?;
        let entry = original.entry(function, 0)?;
        let declaration = contract
            .executable
            .program
            .functions()
            .get(function.0)
            .filter(|declaration| declaration.id() == function)
            .and_then(|declaration| declaration.as_ordinary())
            .ok_or_else(invalid)?;
        match declaration.parameters.as_slice() {
            [] => {}
            [id] => {
                let parameter = contract
                    .executable
                    .program
                    .parameters()
                    .get(id.0)
                    .ok_or_else(invalid)?;
                if parameter.id != *id || parameter.function != function {
                    return Err(invalid());
                }
                append(&mut sites, key(entry, 0))?;
            }
            _ => return Err(invalid()),
        }

        if source.peek().map(|site| site.function) != Some(function) {
            return Err(invalid());
        }
        while let Some(site) = source.next_if(|site| site.function == function) {
            original.work(1)?;
            let owner = original.site(site, 0)?;
            match site.role {
                Role::Expression => {
                    // Specialized expression roles share the producer's site
                    // zero. In particular a hold and its converted CallResult
                    // share a static site while representing distinct phases.
                    let expression = original.expression(site.ordinal)?;
                    append(&mut sites, key(owner, 0))?;
                    if trapping_function == Some(function)
                        && matches!(expression.ty, ExprType::Range(_))
                        && matches!(
                            expression.kind,
                            ExprKind::Binary {
                                op: BinaryOp::Subtract,
                                ..
                            }
                        )
                    {
                        if std::mem::replace(&mut widened, true) {
                            return Err(invalid());
                        }
                        append(&mut sites, key(owner, 1))?;
                    }
                }
                Role::Statement => {
                    match original
                        .body(function, site.block)?
                        .statements()
                        .get(site.statement)
                    {
                        Some(Statement::Let { .. }) => append(&mut sites, key(owner, 0))?,
                        Some(Statement::CopyFieldAssign { .. }) => {}
                        _ => return Err(invalid()),
                    }
                }
                Role::Terminator => match original.body(function, site.block)?.terminator() {
                    Terminator::Return { .. } if function == root => {
                        append(&mut sites, key(owner, 0))?;
                    }
                    Terminator::Return { .. }
                    | Terminator::Branch { .. }
                    | Terminator::Goto { .. } => {}
                    _ => return Err(invalid()),
                },
            }
        }
    }
    if source.next().is_some() || sites.len() != count || widened != trapping_function.is_some() {
        return Err(invalid());
    }
    Ok(sites)
}
