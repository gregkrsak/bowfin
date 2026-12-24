//! Explicit cleanup metadata emitted while structured lexical HIR still exists.
//! Runtime consumers use only this MIR artifact, never a HIR scope walk.
use super::*;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScopeId(pub(crate) usize);
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Scope {
    pub(crate) id: ScopeId,
    pub(crate) span: Span,
    pub(crate) parent: Option<ScopeId>,
    pub(crate) owners: Vec<LocalId>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Initialization {
    pub(crate) statement: usize,
    pub(crate) local: LocalId,
    pub(crate) scope: ScopeId,
    pub(crate) origin: Origin,
}
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Block {
    pub(crate) enter: Option<(ScopeId, Origin)>,
    pub(crate) initialize: Vec<Initialization>,
    /// Innermost first. Return applies this only after protecting its result.
    pub(crate) exit: Vec<ScopeId>,
    pub(crate) exit_origin: Option<Origin>,
}
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Flow {
    pub(crate) scopes: Vec<Scope>,
    pub(crate) blocks: Vec<Block>,
    pub(crate) parameters: Vec<hir::ParameterId>,
    pub(crate) protected_return: bool,
}
impl Flow {
    pub(crate) fn validate_bounded(
        &self,
        function: &MirFunction,
    ) -> Result<(), hir::resources::PlanError> {
        if self.blocks.len() != function.blocks.len() {
            return Err("cleanup block correspondence".into());
        }
        let mut entered = Vec::new();
        #[cfg(test)]
        if !self.scopes.is_empty() {
            temporaries::allocation()?;
        }
        entered
            .try_reserve_exact(self.scopes.len())
            .map_err(|_| hir::resources::PlanError::Host("MIR cleanup validation allocation"))?;
        entered.resize(self.scopes.len(), false);
        for (i, s) in self.scopes.iter().enumerate() {
            if s.id != ScopeId(i)
                || s.parent.is_some_and(|p| p.0 >= i)
                || s.span.line == 0
                || s.span.column == 0
                || s.span.start > s.span.end
            {
                return Err("invalid cleanup scope identity or parent".into());
            }
            for (j, owner) in s.owners.iter().enumerate() {
                if s.owners[..j].contains(owner) {
                    return Err("duplicate lexical owner declaration".into());
                }
            }
        }
        for (i, b) in self.blocks.iter().enumerate() {
            if let Some((scope, origin)) = b.enter {
                let was = entered.get_mut(scope.0).ok_or("foreign scope activation")?;
                if *was
                    || origin.kind != OriginKind::ScopeEntry
                    || self.scopes[scope.0].span != origin.span
                {
                    return Err("duplicate scope entry or invalid origin".into());
                }
                *was = true;
            }
            for (j, init) in b.initialize.iter().enumerate() {
                let scope = self
                    .scopes
                    .get(init.scope.0)
                    .ok_or("foreign initialization scope")?;
                if !scope.owners.contains(&init.local)
                    || init.origin.kind != OriginKind::OwnerInitialization
                    || b.initialize[..j]
                        .iter()
                        .any(|p| p.statement == init.statement)
                {
                    return Err("invalid successful owner initialization".into());
                }
                if !matches!(function.blocks[i].statements.get(init.statement), Some(Statement::Let {local, span,..}) if *local == init.local && *span == init.origin.span)
                    && !matches!(function.blocks[i].statements.get(init.statement), Some(Statement::BindResult {local, pattern_origin,..}) if *local == init.local && *pattern_origin == init.origin.span)
                {
                    return Err("initialization does not match MIR owner".into());
                }
            }
            for (j, scope) in b.exit.iter().enumerate() {
                let s = self.scopes.get(scope.0).ok_or("foreign exit scope")?;
                if b.exit[..j].contains(scope) {
                    return Err("duplicate scope cleanup".into());
                }
                if let Some(next) = b.exit.get(j + 1) {
                    if s.parent != Some(*next) {
                        return Err("cleanup exit order is not inner-to-outer".into());
                    }
                }
            }
            if !b.exit.is_empty()
                && b.exit_origin
                    .map_or(true, |o| o.kind != OriginKind::ScopeExit)
            {
                return Err("cleanup exit origin missing".into());
            }
        }
        if entered.contains(&false) {
            return Err("missing lexical scope activation".into());
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> MirProgram {
        let p = hir::resources::fixture();
        p.validate_record_expressions().unwrap();
        crate::ownership::check(&p).unwrap();
        lower_with_origins(&p).unwrap().0
    }
    #[test]
    fn lexical_scope_activation_and_parameter_cleanup_survive_lowering() {
        let m = fixture();
        let f = &m.functions()[1];
        let flow = f.cleanup.as_ref().unwrap();
        assert_eq!(flow.scopes.len(), 1);
        assert_eq!(flow.blocks[0].exit, vec![ScopeId(0)]);
        assert_eq!(flow.parameters.len(), 1);
        f.validate().unwrap();
    }
    #[test]
    fn duplicate_cleanup_rejects_even_without_live_slots() {
        let mut m = fixture();
        let f = &mut m.functions[1];
        f.cleanup.as_mut().unwrap().blocks[0].exit.push(ScopeId(0));
        assert!(f.validate().is_err());
    }
    #[test]
    fn missing_activation_is_malformed() {
        let mut m = fixture();
        let f = &mut m.functions[1];
        f.cleanup.as_mut().unwrap().blocks[0].enter = None;
        assert!(f.validate().is_err());
    }
    #[test]
    fn synthesized_exit_requires_cleanup_origin() {
        let mut m = fixture();
        let f = &mut m.functions[1];
        f.cleanup.as_mut().unwrap().blocks[0].exit_origin = None;
        assert!(f.validate().is_err());
    }
}

#[cfg(test)]
mod issue_226_coverage_tests {
    use super::*;
    use crate::effects::{custody, Declaration, EffectSet};
    use crate::{compile_source, hir};

    // Verify fail-closed MIR validation across malformed cleanup flow tables,
    // inconsistent MIR effect declarations, foreign cleanup effect witness
    // attachment, pure no-temporary early exit, and temporary lowering plus
    // de-arming across IfValue, RecordConstruct, Unary, Binary, Match, If, and While.
    #[test]
    fn issue_226_mir_cleanup_temporaries_and_effect_validation_guards() {
        // 1. Cleanup flow validation fail-closed checks: block correspondence,
        // duplicate lexical owner declaration, and foreign initialization scope.
        let res_prog = hir::resources::fixture();
        res_prog.validate_record_expressions().unwrap();
        crate::ownership::check(&res_prog).unwrap();
        let clean_mir = lower_with_origins(&res_prog).unwrap().0;
        let base_fn = clean_mir
            .functions()
            .iter()
            .find(|f| {
                f.cleanup
                    .as_ref()
                    .is_some_and(|c| !c.scopes.is_empty() && !c.blocks.is_empty())
            })
            .expect("function with cleanup scopes")
            .clone();
        assert_eq!(base_fn.validate(), Ok(()));

        // Block count mismatch between cleanup::Flow and MirFunction.
        let mut bad_blocks = base_fn.clone();
        bad_blocks.cleanup.as_mut().unwrap().blocks.pop();
        assert_eq!(bad_blocks.validate(), Err("cleanup block correspondence"));

        // Duplicate LocalId inside a single lexical cleanup Scope.
        let mut dup_owner_fn = base_fn.clone();
        let sample_local = hir::LocalId(0);
        let scope0 = &mut dup_owner_fn.cleanup.as_mut().unwrap().scopes[0];
        scope0.owners.push(sample_local);
        scope0.owners.push(sample_local);
        assert_eq!(
            dup_owner_fn.validate(),
            Err("duplicate lexical owner declaration")
        );

        // Initialization referencing an out-of-bounds ScopeId.
        let init_prog = hir::resources::fixture_with("fn sample(){let a=acquire();}");
        init_prog.validate_record_expressions().unwrap();
        crate::ownership::check(&init_prog).unwrap();
        let mut init_mir = lower_with_origins(&init_prog).unwrap().0;
        let sample_mir_fn = init_mir
            .functions
            .iter_mut()
            .find(|f| {
                f.cleanup
                    .as_ref()
                    .is_some_and(|c| c.blocks.iter().any(|b| !b.initialize.is_empty()))
            })
            .expect("sample function with owner initialization");
        for blk in &mut sample_mir_fn.cleanup.as_mut().unwrap().blocks {
            if let Some(init) = blk.initialize.first_mut() {
                init.scope = cleanup::ScopeId(999);
                break;
            }
        }
        assert_eq!(
            sample_mir_fn.validate(),
            Err("foreign initialization scope")
        );

        // 2. Invalid MIR effect declaration (non-empty set with missing origins)
        // fails closed in MirFunction::validate.
        let eff_prog = compile_source("fn f() effects io {}").unwrap();
        let mut eff_mir = lower(&eff_prog);
        let mut io_only = EffectSet::EMPTY;
        io_only.insert(crate::effects::Effect::Io);
        let invalid_span = crate::lexer::Span {
            line: 0,
            column: 1,
            start: 0,
            end: 1,
        };
        eff_mir.functions[0].effects = Declaration::synthetic(io_only, invalid_span);
        assert_eq!(
            eff_mir.functions[0].validate(),
            Err("invalid MIR effect declaration")
        );

        // 3. Attaching a cleanup effect witness for an unknown FunctionId fails
        // closed with a PlanError::Integrity guard.
        let foreign_site = custody::Site {
            function: hir::FunctionId(9999),
            holder: custody::Holder::Place(hir::Place::Local(hir::LocalId(0))),
            plan: crate::hir::resources::CleanupType::Record(hir::RecordId(0)),
            effects: io_only,
            kind: custody::Kind::Fallthrough,
            origin: eff_prog.functions()[0].span(),
        };
        let attach_err = attach_cleanup_effects(&mut eff_mir, &[foreign_site])
            .expect_err("foreign cleanup witness must fail closed");
        assert_eq!(
            attach_err,
            hir::resources::PlanError::Integrity("foreign cleanup effect witness function")
        );

        // 4. Direct temporaries::Flow::lower early Ok(None) on a pure program
        // with zero cleanup plans, zero Result types, and no trusted catalog.
        let pure_prog =
            compile_source("type P = range 0..10; fn add_one(v: P) -> P { return v + 1; }")
                .unwrap();
        let pure_fn = pure_prog.functions()[0].as_ordinary().unwrap();
        assert_eq!(
            temporaries::Flow::lower(&pure_prog, &pure_fn.body, &[None]),
            Ok(None)
        );

        // 5. Lowering a Result-and-LSEC program exercising temporary regions and
        // de-arming across IfValue, RecordConstruct, Unary, Binary, Match, If,
        // and While statements, and validating every resulting MirFunction.
        let complex_src = "
type Val = range 0..50;
record Pair { a: Val, b: Val }
linear record Ticket { id: Val }

function drop_ticket(t: Ticket) {
    let Ticket { id } = t;
    let _u = id;
}

function check_res(r: Result<success: Val, failure: Val>) -> bool {
    match r {
        Ok(v) => { return v <= 25; }
        Error(e) => { return e == 0; }
    }
}

function mk_val(v: Val) -> Val {
    return v;
}

function step(allow: bool, v: Val) -> Result<success: Val, failure: Val> {
    if allow {
        return Ok(v);
    }
    return Error(mk_val(1));
}

function exercise(flag: bool, incoming: Ticket) -> Result<success: Pair, failure: Val> {
    on error drop_ticket(incoming);
    let init_a = if check_res(Ok(mk_val(5))) { mk_val(5) } else { mk_val(2) };
    let mut current = Pair {
        a: init_a,
        b: 3
    };
    let cond_a = !check_res(Error(mk_val(1))) && (check_res(Ok(mk_val(2))) == check_res(Ok(mk_val(3))));
    if cond_a {
        let next_a = if flag { mk_val(10) } else { mk_val(12) };
        current.a = next_a;
    } else {
        current.b = 8;
    }
    while flag {
        if !check_res(Ok(mk_val(10))) {
            current.a += 1;
        }
        break;
    }
    let chosen_ticket = if flag { incoming } else { incoming };
    let Ticket { id } = chosen_ticket;
    let gate = step(flag, id) or return;
    let probed = step(true, gate);
    match probed {
        Ok(v) => {
            current = Pair { a: v, b: current.b };
        }
        Error(e) => {
            return Error(e);
        }
    }
    return Ok(current);
}
";
        let complex_prog = compile_source(complex_src).expect("compile complex MIR fixture");
        let lowered = lower(&complex_prog);
        for mir_fn in lowered.functions() {
            assert_eq!(mir_fn.validate(), Ok(()));
        }
    }
}
