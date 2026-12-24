//! Source-derived temporary authority. These IDs are never borrowable HIR places.
//! Ordering here describes evaluation sites; successful creation order is dynamic.
use super::*;
use hir::resources::PlanError;
use hir::{ExprKind, ExprType, FieldId, ParameterId, RecordId};

#[cfg(test)]
thread_local! {
    pub(crate) static FAIL_ALLOCATION: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}
#[cfg(test)]
pub(super) fn allocation() -> Result<(), PlanError> {
    #[cfg(test)]
    FAIL_ALLOCATION.with(|remaining| {
        if let Some(n) = remaining.get() {
            if n == 0 {
                return Err(PlanError::Host("synthetic temporary authority allocation"));
            }
            remaining.set(Some(n - 1));
        }
        Ok(())
    })?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RegionId(pub(crate) usize);
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SiteId(pub(crate) usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Destination {
    Match,
    ResultPayload(hir::ResultTypeId, hir::ResultTag),
    Local(LocalId),
    Assign(LocalId),
    Field(LocalId, RecordId, FieldId),
    ReferenceField(Place, RecordId, FieldId),
    Dereference(Place),
    Replacement(LocalId),
    Return,
    Condition,
    NoValue(FunctionId),
    Parameter(ParameterId),
    TrustedArgument(hir::TrustedOperationId, usize),
    Pending(RecordId, FieldId),
    Operand,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Region {
    pub(crate) id: RegionId,
    pub(crate) parent: Option<RegionId>,
    pub(crate) evaluation: Option<usize>,
    pub(crate) retirement: Origin,
    pub(crate) publication: Origin,
    pub(crate) protect_result: bool,
    pub(crate) retire_before_publication: bool,
    pub(crate) destination: Destination,
    pub(crate) origin: Origin,
    pub(crate) roots: Vec<SiteId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Site {
    pub(crate) id: SiteId,
    pub(crate) region: RegionId,
    pub(crate) ty: ExprType,
    pub(crate) plan: Option<hir::resources::CleanupType>,
    pub(crate) result_plan: Option<hir::ResultTypeId>,
    pub(crate) destination: Destination,
    pub(crate) origin: Origin,
    pub(crate) transfer: Origin,
    pub(crate) cleanup: Origin,
    pub(crate) children: Vec<SiteId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Point {
    pub(crate) block: BasicBlockId,
    pub(crate) statement: usize,
    pub(crate) region: RegionId,
    pub(crate) site: Option<SiteId>,
    pub(crate) begin: bool,
    pub(crate) complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Flow {
    pub(crate) evaluations: usize,
    pub(crate) points: Vec<Point>,
    pub(crate) regions: Vec<Region>,
    pub(crate) sites: Vec<Site>,
}

impl Flow {
    pub(crate) fn lower(
        p: &hir::Program,
        body: &[ValueStatement],
        plans: &[Option<hir::resources::CleanupPlan>],
    ) -> Result<Option<Self>, PlanError> {
        if plans.iter().all(Option::is_none) && p.result_types().is_empty() && p.trusted.is_none() {
            return Ok(None);
        }
        let mut flow = Self::default();
        let mut compensations = Vec::new();
        flow.body(p, body, plans, &mut compensations)?;
        // At most one MIR point per retained expression site: initializer
        // conditions and leaves replace, rather than duplicate, the root.
        #[cfg(test)]
        if !flow.sites.is_empty() {
            allocation()?;
        }
        flow.points
            .try_reserve_exact(flow.sites.len())
            .map_err(|_| PlanError::Host("temporary point allocation"))?;
        Ok((!flow.regions.is_empty()).then_some(flow))
    }

    fn bearing(e: &TypedExpr, plans: &[Option<hir::resources::CleanupPlan>]) -> bool {
        if matches!(e.ty, ExprType::Result(_) | ExprType::Resource(_)) {
            return true;
        }
        if matches!(e.ty, ExprType::Record(id) if plans.get(id.0).is_some_and(Option::is_some)) {
            return true;
        }
        match &e.kind {
            ExprKind::Call { arguments, .. } | ExprKind::TrustedCall { arguments, .. } => {
                arguments.iter().any(|e| Self::bearing(e, plans))
            }
            ExprKind::RecordConstruct { fields, .. } => {
                fields.iter().any(|f| Self::bearing(&f.value, plans))
            }
            ExprKind::IfValue {
                condition,
                then_value,
                else_value,
            } => [condition, then_value, else_value]
                .iter()
                .any(|e| Self::bearing(e, plans)),
            ExprKind::Unary { operand, .. } => Self::bearing(operand, plans),
            ExprKind::Binary { left, right, .. } => {
                Self::bearing(left, plans) || Self::bearing(right, plans)
            }
            _ => false,
        }
    }

    fn region(
        &mut self,
        parent: Option<RegionId>,
        destination: Destination,
        span: Span,
    ) -> Result<RegionId, PlanError> {
        let id = RegionId(self.regions.len());
        #[cfg(test)]
        allocation()?;
        self.regions
            .try_reserve_exact(1)
            .map_err(|_| PlanError::Host("temporary region allocation"))?;
        self.regions.push(Region {
            id,
            parent,
            evaluation: None,
            retirement: Origin {
                span,
                kind: OriginKind::TemporaryRetirement,
            },
            publication: Origin {
                span,
                kind: OriginKind::DestinationPublication,
            },
            protect_result: !matches!(
                destination,
                Destination::NoValue(_) | Destination::Pending(_, _)
            ),
            retire_before_publication: !matches!(destination, Destination::Pending(_, _)),
            destination,
            origin: Origin {
                span,
                kind: OriginKind::TemporaryRegion,
            },
            roots: Vec::new(),
        });
        Ok(id)
    }

    fn expression(
        &mut self,
        p: &hir::Program,
        e: &TypedExpr,
        region: RegionId,
        destination: Destination,
        plans: &[Option<hir::resources::CleanupPlan>],
    ) -> Result<SiteId, PlanError> {
        let id = SiteId(self.sites.len());
        let plan = match e.ty {
            ExprType::Record(r) if plans.get(r.0).is_some_and(Option::is_some) => {
                Some(hir::resources::CleanupType::Record(r))
            }
            ExprType::Resource(r) => Some(hir::resources::CleanupType::Resource(r)),
            _ => None,
        };
        #[cfg(test)]
        allocation()?;
        self.sites
            .try_reserve_exact(1)
            .map_err(|_| PlanError::Host("temporary site allocation"))?;
        self.sites.push(Site {
            id,
            region,
            ty: e.ty,
            plan,
            result_plan: match e.ty {
                ExprType::Result(id) => Some(id),
                _ => None,
            },
            destination,
            origin: Origin {
                span: e.span,
                kind: OriginKind::TemporaryCreation,
            },
            transfer: Origin {
                span: e.span,
                kind: OriginKind::TemporaryTransfer,
            },
            cleanup: Origin {
                span: e.span,
                kind: OriginKind::TemporaryCleanup,
            },
            children: Vec::new(),
        });
        let mut children = Vec::new();
        let count = match &e.kind {
            ExprKind::ResultConstruct { .. } => 1,
            ExprKind::Call { arguments, .. } | ExprKind::TrustedCall { arguments, .. } => {
                arguments.len()
            }
            ExprKind::RecordConstruct { fields, .. } => fields.len(),
            ExprKind::IfValue { .. } => 3,
            ExprKind::Unary { .. } => 1,
            ExprKind::Binary { .. } => 2,
            _ => 0,
        };
        #[cfg(test)]
        if count > 0 {
            allocation()?;
        }
        children
            .try_reserve_exact(count)
            .map_err(|_| PlanError::Host("temporary child allocation"))?;
        match &e.kind {
            ExprKind::ResultConstruct {
                result,
                tag,
                payload,
                ..
            } => {
                children.push(self.expression(
                    p,
                    payload,
                    region,
                    Destination::ResultPayload(*result, *tag),
                    plans,
                )?);
            }
            ExprKind::Call {
                function,
                arguments,
            } => {
                let callee = p
                    .function(*function)
                    .as_ordinary()
                    .expect("checked ordinary call");
                for (e, parameter) in arguments.iter().zip(&callee.parameters) {
                    children.push(self.expression(
                        p,
                        e,
                        region,
                        Destination::Parameter(*parameter),
                        plans,
                    )?);
                }
            }
            ExprKind::TrustedCall {
                operation,
                arguments,
            } => {
                for (index, e) in arguments.iter().enumerate() {
                    children.push(self.expression(
                        p,
                        e,
                        region,
                        Destination::TrustedArgument(*operation, index),
                        plans,
                    )?);
                }
            }
            ExprKind::RecordConstruct { record, fields } => {
                for field in fields {
                    let destination = Destination::Pending(*record, field.field);
                    let child = self.region(Some(region), destination, field.span)?;
                    let root = self.expression(p, &field.value, child, destination, plans)?;
                    self.root(child, root)?;
                    children.push(root);
                }
            }
            ExprKind::IfValue {
                condition,
                then_value,
                else_value,
            } => {
                children.push(self.expression(
                    p,
                    condition,
                    region,
                    Destination::Condition,
                    plans,
                )?);
                children.push(self.expression(p, then_value, region, destination, plans)?);
                children.push(self.expression(p, else_value, region, destination, plans)?);
            }
            ExprKind::Unary { operand, .. } => {
                children.push(self.expression(p, operand, region, Destination::Operand, plans)?)
            }
            ExprKind::Binary { left, right, .. } => {
                children.push(self.expression(p, left, region, Destination::Operand, plans)?);
                children.push(self.expression(p, right, region, Destination::Operand, plans)?);
            }
            _ => {}
        }
        self.sites[id.0].children = children;
        Ok(id)
    }

    fn full(
        &mut self,
        p: &hir::Program,
        values: &[&TypedExpr],
        destination: Destination,
        span: Span,
        plans: &[Option<hir::resources::CleanupPlan>],
    ) -> Result<(), PlanError> {
        let evaluation = self.evaluations;
        self.evaluations += 1;
        if !values.iter().any(|e| Self::bearing(e, plans)) {
            return Ok(());
        }
        let region = self.region(None, destination, span)?;
        self.regions[region.0].evaluation = Some(evaluation);
        for e in values {
            let root = self.expression(p, e, region, destination, plans)?;
            self.root(region, root)?;
        }
        Ok(())
    }

    fn root(&mut self, region: RegionId, site: SiteId) -> Result<(), PlanError> {
        let roots = &mut self.regions[region.0].roots;
        #[cfg(test)]
        allocation()?;
        roots
            .try_reserve_exact(1)
            .map_err(|_| PlanError::Host("temporary root allocation"))?;
        roots.push(site);
        Ok(())
    }

    fn call_no_value_region(
        &mut self,
        p: &hir::Program,
        function: FunctionId,
        arguments: &[TypedExpr],
        span: Span,
        plans: &[Option<hir::resources::CleanupPlan>],
    ) -> Result<(), PlanError> {
        let evaluation = self.evaluations;
        self.evaluations += 1;
        if arguments.iter().any(|e| Self::bearing(e, plans)) {
            let r = self.region(None, Destination::NoValue(function), span)?;
            self.regions[r.0].evaluation = Some(evaluation);
            let f = p
                .function(function)
                .as_ordinary()
                .expect("ordinary statement call");
            for (e, parameter) in arguments.iter().zip(&f.parameters) {
                let root = self.expression(p, e, r, Destination::Parameter(*parameter), plans)?;
                self.root(r, root)?;
            }
        }
        Ok(())
    }

    fn body(
        &mut self,
        p: &hir::Program,
        body: &[ValueStatement],
        plans: &[Option<hir::resources::CleanupPlan>],
        compensations: &mut Vec<LoweredCompensation>,
    ) -> Result<(), PlanError> {
        for s in body {
            match s {
                ValueStatement::Match {
                    scrutinee,
                    arms,
                    span,
                } => {
                    self.full(p, &[scrutinee], Destination::Match, *span, plans)?;
                    dearm_moved_places(scrutinee, compensations);
                    let saved = compensations.clone();
                    let mut survivor = None;
                    for arm in arms {
                        let mut arm_comps = saved.clone();
                        self.body(p, &arm.body, plans, &mut arm_comps)?;
                        if falls_through(&arm.body) {
                            survivor = Some(arm_comps);
                        }
                    }
                    if let Some(next) = survivor {
                        *compensations = next;
                    }
                }
                ValueStatement::Let {
                    local,
                    initializer,
                    span,
                    propagation,
                } => {
                    self.full(
                        p,
                        &[initializer],
                        if propagation.is_some() {
                            Destination::Match
                        } else {
                            Destination::Local(*local)
                        },
                        *span,
                        plans,
                    )?;
                    dearm_moved_places(initializer, compensations);
                    if propagation.is_some() {
                        for comp in compensations.iter().rev() {
                            self.call_no_value_region(
                                p,
                                comp.function,
                                &comp.arguments,
                                comp.span,
                                plans,
                            )?;
                        }
                    }
                }
                ValueStatement::RecordDestructure {
                    scrutinee_local,
                    initializer,
                    span,
                    ..
                } => {
                    self.full(
                        p,
                        &[initializer],
                        Destination::Local(*scrutinee_local),
                        *span,
                        plans,
                    )?;
                    dearm_moved_places(initializer, compensations);
                }
                ValueStatement::Assign { local, value, span } => {
                    self.full(
                        p,
                        &[value],
                        if matches!(value.ty, ExprType::Record(_)) {
                            Destination::Replacement(*local)
                        } else {
                            Destination::Assign(*local)
                        },
                        *span,
                        plans,
                    )?;
                    dearm_moved_places(value, compensations);
                }
                ValueStatement::CopyFieldAssign {
                    owner,
                    record,
                    field,
                    value,
                    span,
                    ..
                } => {
                    self.full(
                        p,
                        &[value],
                        Destination::Field(*owner, *record, *field),
                        *span,
                        plans,
                    )?;
                    dearm_moved_places(value, compensations);
                }
                ValueStatement::CopyReferenceFieldAssign {
                    reference,
                    record,
                    field,
                    value,
                    span,
                    ..
                } => {
                    self.full(
                        p,
                        &[value],
                        Destination::ReferenceField(*reference, *record, *field),
                        *span,
                        plans,
                    )?;
                    dearm_moved_places(value, compensations);
                }
                ValueStatement::DerefAssign {
                    reference,
                    value,
                    span,
                } => {
                    self.full(
                        p,
                        &[value],
                        Destination::Dereference(*reference),
                        *span,
                        plans,
                    )?;
                    dearm_moved_places(value, compensations);
                }
                ValueStatement::Return { value, span } => {
                    self.full(p, &[value], Destination::Return, *span, plans)?;
                    dearm_moved_places(value, compensations);
                }
                ValueStatement::CallNoValue {
                    function,
                    arguments,
                    span,
                } => {
                    self.call_no_value_region(p, *function, arguments, *span, plans)?;
                    for argument in arguments {
                        dearm_moved_places(argument, compensations);
                    }
                }
                ValueStatement::OnError {
                    target,
                    function,
                    arguments,
                    span,
                } => {
                    compensations.push(LoweredCompensation {
                        target: *target,
                        function: *function,
                        arguments: arguments.clone(),
                        span: *span,
                    });
                }
                ValueStatement::If {
                    condition,
                    then_body,
                    else_body,
                    span,
                } => {
                    self.full(p, &[condition], Destination::Condition, *span, plans)?;
                    dearm_moved_places(condition, compensations);
                    let mut then_comps = compensations.clone();
                    let mut else_comps = compensations.clone();
                    self.body(p, then_body, plans, &mut then_comps)?;
                    self.body(p, else_body, plans, &mut else_comps)?;
                    if falls_through(then_body) {
                        *compensations = then_comps;
                    } else if falls_through(else_body) {
                        *compensations = else_comps;
                    }
                }
                ValueStatement::While {
                    condition,
                    body,
                    span,
                } => {
                    self.full(p, &[condition], Destination::Condition, *span, plans)?;
                    dearm_moved_places(condition, compensations);
                    let mut body_comps = compensations.clone();
                    self.body(p, body, plans, &mut body_comps)?;
                }
                _ => {}
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flow(body: &str) -> Flow {
        let p = hir::resources::fixture_with(body);
        p.validate_record_expressions().unwrap();
        crate::ownership::check(&p).unwrap();
        let (m, _) = lower_with_origins(&p).unwrap();
        m.functions.last().unwrap().temporaries.clone().unwrap()
    }

    #[test]
    fn conditional_initializer_keeps_one_source_region_across_cfg() {
        let f = flow("fn demo(){let a=acquire();let chosen=if true{a}else{acquire()};}");
        assert_eq!(f.regions.len(), 2);
        let r = &f.regions[1];
        let root = &f.sites[r.roots[0].0];
        assert_eq!(root.children.len(), 3);
        assert!(root.children.iter().all(|id| f.sites[id.0].region == r.id));
        assert!(r.parent.is_none());
    }

    #[test]
    fn call_sites_bind_exact_parameter_destinations_in_written_order() {
        let f =
            flow("fn take(a:Leaf,b:Leaf){}fn demo(){let a=acquire();let b=acquire();take(a,b);}");
        let r = f.regions.last().unwrap();
        assert_eq!(r.roots.len(), 2);
        let destinations: Vec<_> = r.roots.iter().map(|s| f.sites[s.0].destination).collect();
        assert!(
            matches!(destinations.as_slice(), [Destination::Parameter(a), Destination::Parameter(b)] if a != b)
        );
    }

    #[test]
    fn nested_call_is_not_an_extra_caller_region() {
        let p = hir::resources::fixture_with("fn pass(a:Leaf)->Leaf{return a;}fn take(a:Leaf){}fn demo(){let a=acquire();take(pass(a));}");
        // The frozen owned-argument boundary now admits this original witness.
        p.validate_record_expressions().unwrap();
        crate::ownership::check(&p).unwrap();
        p.validate_record_expressions_without_resources().unwrap();
        let body = &p.functions.last().unwrap().as_ordinary().unwrap().body;
        let f = Flow::lower(&p, body, &p.resources.plans(&p).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(f.regions.len(), 2);
        let r = f.regions.last().unwrap();
        let root = &f.sites[r.roots[0].0];
        assert_eq!(root.children.len(), 1);
        assert_eq!(f.sites[root.children[0].0].region, r.id);
    }

    #[test]
    fn unused_catalog_does_not_create_resource_free_regions() {
        let p = hir::resources::fixture_with("fn demo(){let flag=true;}");
        let (m, _) = lower_with_origins(&p).unwrap();
        assert!(m.functions.last().unwrap().temporaries.is_none());
    }
}
