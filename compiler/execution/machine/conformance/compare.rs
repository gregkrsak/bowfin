//! Observation validation precedes correspondence. Neither stage executes,
//! repairs or acquires authority over the retained interpreter state.
use super::*;
mod references;
mod transitions;

// Private discriminators can remove one guard at a time. Production always
// enforces every guard; no public option or capture-sealing bypass exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protection {
    Seal = 1,
    Queue = 2,
    Operand = 4,
    Resurrection = 8,
    Duplicate = 16,
    Access = 32,
    Control = 64,
}
#[cfg(test)]
thread_local! {
    static DISABLED_PROTECTIONS: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
    static REJECTED_PROTECTION: std::cell::Cell<Option<Protection>> = const { std::cell::Cell::new(None) };
}
fn protection(boundary: Protection, condition: bool) -> Valid {
    #[cfg(test)]
    if DISABLED_PROTECTIONS.with(|mask| mask.get() & boundary as u8 != 0) {
        return Ok(());
    }
    #[cfg(test)]
    if !condition {
        REJECTED_PROTECTION.with(|slot| slot.set(Some(boundary)));
    }
    let _ = boundary;
    require(condition)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    Equal,
    Different { record: usize },
    Inconclusive(Incomplete),
}
#[derive(Clone, Copy, Debug)]
pub struct ComparisonLimits {
    pub records: usize,
    pub nodes: usize,
    pub work: usize,
    pub storage: usize,
}
impl Default for ComparisonLimits {
    fn default() -> Self {
        Self {
            records: 262_144,
            nodes: 65_536,
            work: 20_000_000,
            storage: 67_108_864,
        }
    }
}
type Valid<T = ()> = Result<T, Incomplete>;
#[cfg_attr(test, track_caller)]
fn require(condition: bool) -> Valid {
    if condition {
        Ok(())
    } else {
        #[cfg(test)]
        eprintln!("invalid observation at {}", std::panic::Location::caller());
        Err(Incomplete::InvalidState)
    }
}
struct Work(usize);
impl Work {
    fn spend(&mut self) -> Valid {
        self.0 = self.0.checked_sub(1).ok_or(Incomplete::Work)?;
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Frame,
    Logical,
    Result,
    Temporary,
    Owner,
    Scope,
    Generation,
    Pending,
    Replacement,
    Staging,
    Realm,
    Sensor,
    Invocation,
    Production,
    Leaf,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key(Kind, u64, u64);
fn key(kind: Kind, id: u64) -> Key {
    Key(kind, id, 0)
}
#[derive(Clone, Copy)]
struct Node {
    key: Key,
    a: u64,
    b: u64,
    parent: Option<Key>,
    ty: Option<ValueType>,
    stamp: usize,
    status: u8,
    born: bool,
    edge: Option<Key>,
    block: usize,
    statement: usize,
    declared: usize,
    payload: Option<(usize, usize)>,
    child: Option<Key>,
    tag: u8,
    origin: Option<Span>,
}
#[derive(Clone, Copy)]
enum Link {
    Reference(Key),
    Borrow(Key, Place, BorrowKind),
    Expected(Key, ValueType),
    Owner(Key, u8),
    Generation(u64, hir::LocalId, u64),
    PayloadParent(Key, Key),
    Completion(Key, Key, usize),
    ProductionCell(Key, Key),
}
#[derive(Clone, Copy)]
struct SlotRow {
    frame: u64,
    place: Place,
    state: u8,
    reference: Option<references::ReferenceValue>,
    reference_root: Option<(u64, usize, usize)>,
}
#[derive(Clone, Copy)]
struct Pair {
    left: Key,
    right: Key,
    seen: usize,
}

/// One reservation covers validation scratch and both directions of the map.
/// The final comparison result has a fixed scalar representation and no writer.
struct Scratch {
    nodes: Vec<Node>,
    links: Vec<Link>,
    slots: Vec<SlotRow>,
    references: Vec<references::History>,
    pairs: Vec<Pair>,
    trusted: Vec<trusted::Event>,
    leaves: Vec<(u8, u64)>,
    temporaries: Vec<Record>,
    controls: Vec<Record>,
    cap: usize,
}
pub(super) fn compatibility_shapes() -> [usize; 8] {
    [
        size_of::<Node>(),
        size_of::<Link>(),
        size_of::<SlotRow>() + size_of::<references::History>(),
        size_of::<Pair>(),
        size_of::<trusted::Event>(),
        size_of::<(u8, u64)>(),
        size_of::<Scratch>(),
        size_of::<Comparison>(),
    ]
}
impl Scratch {
    fn new(limits: ComparisonLimits, schedule: contract::Schedule) -> Valid<Self> {
        let units: usize =
            schedule.comparison[..6].iter().sum::<usize>() + 2 * schedule.observation[0];
        let bytes = limits
            .nodes
            .checked_mul(units)
            .and_then(|n| n.checked_add(schedule.comparison[6]))
            .and_then(|n| n.checked_add(schedule.comparison[7]));
        if limits.records == 0
            || limits.records > 1_048_576
            || limits.nodes == 0
            || limits.nodes > 1_048_576
            || limits.work == 0
            || limits.work > 100_000_000
            || limits.storage > 268_435_456
            || bytes.map_or(true, |n| n > limits.storage)
        {
            return Err(Incomplete::Admission);
        }
        let mut s = Self {
            nodes: Vec::new(),
            links: Vec::new(),
            slots: Vec::new(),
            references: Vec::new(),
            pairs: Vec::new(),
            trusted: Vec::new(),
            leaves: Vec::new(),
            temporaries: Vec::new(),
            controls: Vec::new(),
            cap: limits.nodes,
        };
        s.nodes
            .try_reserve_exact(limits.nodes)
            .map_err(|_| Incomplete::Allocation)?;
        s.links
            .try_reserve_exact(limits.nodes)
            .map_err(|_| Incomplete::Allocation)?;
        s.slots
            .try_reserve_exact(limits.nodes)
            .map_err(|_| Incomplete::Allocation)?;
        s.references
            .try_reserve_exact(limits.nodes)
            .map_err(|_| Incomplete::Allocation)?;
        s.pairs
            .try_reserve_exact(limits.nodes)
            .map_err(|_| Incomplete::Allocation)?;
        s.trusted
            .try_reserve_exact(limits.nodes)
            .map_err(|_| Incomplete::Allocation)?;
        s.leaves
            .try_reserve_exact(limits.nodes)
            .map_err(|_| Incomplete::Allocation)?;
        s.temporaries
            .try_reserve_exact(limits.nodes)
            .map_err(|_| Incomplete::Allocation)?;
        s.controls
            .try_reserve_exact(limits.nodes)
            .map_err(|_| Incomplete::Allocation)?;
        Ok(s)
    }
    fn clear(&mut self) {
        self.nodes.clear();
        self.links.clear();
        self.slots.clear();
        self.references.clear();
        self.trusted.clear();
        self.leaves.clear();
        self.temporaries.clear();
        self.controls.clear();
    }
    fn find(&self, k: Key, work: &mut Work) -> Valid<Option<usize>> {
        for (index, n) in self.nodes.iter().enumerate() {
            work.spend()?;
            if n.key == k {
                return Ok(Some(index));
            }
        }
        Ok(None)
    }
    fn node(&mut self, n: Node, declaration: bool, work: &mut Work) -> Valid<usize> {
        require(n.key.1 != ABSENT)?;
        if let Some(index) = self.find(n.key, work)? {
            let old = self.nodes[index];
            // Staging slots may retire and later be reused. Their active
            // lifetimes, rather than their container numbers, are identities.
            if n.key.0 == Kind::Staging && old.stamp.saturating_add(1) < n.stamp {
                self.nodes[index] = n;
                return Ok(index);
            }
            require(old.a == n.a && old.b == n.b && old.parent == n.parent)?;
            if let (Some(a), Some(b)) = (old.ty, n.ty) {
                require(a == b)?;
            }
            if declaration {
                if n.key.0 == Kind::Frame {
                    require(old.status == 0)?;
                }
                require(old.declared != n.stamp)?;
                self.nodes[index].declared = n.stamp;
            }
            self.nodes[index].stamp = n.stamp;
            self.nodes[index].ty = old.ty.or(n.ty);
            Ok(index)
        } else {
            if self.nodes.len() == self.cap {
                return Err(Incomplete::Records);
            }
            self.nodes.push(n);
            Ok(self.nodes.len() - 1)
        }
    }
    fn link(&mut self, l: Link) -> Valid {
        if self.links.len() == self.cap {
            return Err(Incomplete::Records);
        }
        self.links.push(l);
        Ok(())
    }
    fn pair(&mut self, a: Key, b: Key, stamp: usize, work: &mut Work) -> Valid<bool> {
        require(a.0 == b.0)?;
        for pair in &mut self.pairs {
            work.spend()?;
            if a.0 == Kind::Staging && pair.seen.saturating_add(1) < stamp {
                continue;
            }
            if pair.left == a || pair.right == b {
                if pair.left != a || pair.right != b {
                    return Ok(false);
                }
                pair.seen = stamp;
                return Ok(true);
            }
        }
        if self.pairs.len() == self.cap {
            return Err(Incomplete::Records);
        }
        self.pairs.push(Pair {
            left: a,
            right: b,
            seen: stamp,
        });
        Ok(true)
    }
}

#[derive(Clone, Copy)]
struct ValueInfo {
    ty: Option<ValueType>,
    handle: Option<Key>,
    extra: usize,
    reference: Option<references::ReferenceValue>,
}
struct Validator<'a, 'b> {
    contract: &'a contract::Contract<'a>,
    records: &'b [Record],
    at: usize,
    scratch: &'b mut Scratch,
    work: &'b mut Work,
    stamp: usize,
    realm: Option<u64>,
    last_fuel: u64,
    snapshots: usize,
    trusted_count: usize,
    leaf_count: usize,
    lineage: usize,
    mask: u8,
    storage: usize,
    limits: ExecutionLimits,
    delivered: bool,
    action_frame: Option<u64>,
    action_plan: Option<usize>,
    action_callee: Option<FunctionId>,
    action_callsite: Option<Span>,
    leaf_birth: Option<u64>,
    cleanup_leaf: Option<u64>,
    publication: Option<u64>,
    delivered_root: Option<u64>,
    transit: Option<u64>,
    transit_type: Option<ValueType>,
    last_depth: usize,
    last_terminal: bool,
    held: usize,
    pending_states: usize,
    control: Option<&'b replay::Controller>,
    logical_count: usize,
    model_host: Option<replay::Address>,
    last_reached: Option<replay::Address>,
    pending_task: Option<(usize, usize)>,
    queue: Option<(usize, usize)>,
    producer: Option<transitions::Producer<'a>>,
    top_bool: Option<bool>,
    top_result: Option<u64>,
}
impl Validator<'_, '_> {
    fn peek(&self) -> Option<Record> {
        self.records.get(self.at).copied()
    }
    fn take(&mut self) -> Valid<Record> {
        self.work.spend()?;
        let r = self.peek().ok_or(Incomplete::InvalidState)?;
        self.at += 1;
        Ok(r)
    }
    fn end(&mut self) -> Valid {
        require(self.take()? == Record::End)
    }
    fn meta(&mut self, part: Part) -> Valid<[u64; 8]> {
        match self.take()? {
            Record::Meta(p, d) if p == part => Ok(d),
            _ => Err(Incomplete::InvalidState),
        }
    }
    fn is_meta(&self, part: Part) -> bool {
        matches!(self.peek(), Some(Record::Meta(p, _)) if p == part)
    }
    fn shape(&self, d: &[u64; 8], count: usize) -> Valid {
        require(d[count..].iter().all(|n| *n == ABSENT))
    }
    fn span(&mut self, span: Span) -> Valid {
        require(span.line > 0 && span.column > 0 && span.start <= span.end)?;
        if span == START {
            return Ok(());
        }
        for site in self.contract.sites() {
            self.work.spend()?;
            if site.origin == span {
                return Ok(());
            }
        }
        for id in self.contract.functions() {
            self.work.spend()?;
            let function = self.contract.executable.program.function(*id);
            if function.span() == span {
                return Ok(());
            }
            let definition = self
                .contract
                .executable
                .function(*id)
                .map_err(|_| Incomplete::InvalidState)?;
            for (_, block) in definition.blocks() {
                self.work.spend()?;
                for statement in block.statements() {
                    self.work.spend()?;
                    if matches!(statement, Statement::BindResult {pattern_origin, ..} if *pattern_origin == span)
                    {
                        return Ok(());
                    }
                }
                if let Terminator::Propagate { operation, .. }
                | Terminator::ForwardError { operation } = block.terminator()
                {
                    if [
                        operation.span,
                        operation.syntax.phrase,
                        operation.syntax.binding,
                    ]
                    .contains(&span)
                    {
                        return Ok(());
                    }
                }
            }
            if let Some(flow) = &definition.temporaries {
                for region in &flow.regions {
                    self.work.spend()?;
                    if [
                        region.origin.span,
                        region.retirement.span,
                        region.publication.span,
                    ]
                    .contains(&span)
                    {
                        return Ok(());
                    }
                }
                for site in &flow.sites {
                    self.work.spend()?;
                    if [site.origin.span, site.transfer.span, site.cleanup.span].contains(&span) {
                        return Ok(());
                    }
                }
            }
            if let Some(flow) = &definition.cleanup {
                for scope in &flow.scopes {
                    self.work.spend()?;
                    if scope.span == span {
                        return Ok(());
                    }
                }
                for block in &flow.blocks {
                    self.work.spend()?;
                    if block.enter.is_some_and(|(_, origin)| origin.span == span)
                        || block.exit_origin.is_some_and(|origin| origin.span == span)
                    {
                        return Ok(());
                    }
                    for initialized in &block.initialize {
                        self.work.spend()?;
                        if initialized.origin.span == span {
                            return Ok(());
                        }
                    }
                }
            }
        }
        #[cfg(test)]
        eprintln!("unbound observation origin: {span:?}");
        Err(Incomplete::InvalidState)
    }
    fn origin_pair(&mut self, origin: Origin) -> Valid {
        if origin.span == START {
            return require(origin.kind == OriginKind::FunctionBoundary);
        }
        for function in self.contract.functions() {
            self.work.spend()?;
            if origin.kind == OriginKind::FunctionBoundary
                && self.contract.executable.program.function(*function).span() == origin.span
            {
                return Ok(());
            }
            // FunctionId is source-global; origin rows follow ordinary MIR order.
            // Resolve that canonical relationship, including verified-ID gaps.
            for (position, ordinary) in self.contract.executable.mir.functions().iter().enumerate()
            {
                self.work.spend()?;
                if ordinary.function() == *function {
                    let row = self
                        .contract
                        .executable
                        .origins
                        .get(position)
                        .ok_or(Incomplete::InvalidState)?;
                    for canonical in row {
                        self.work.spend()?;
                        if *canonical == origin {
                            return Ok(());
                        }
                    }
                    break;
                }
            }
            let definition = self
                .contract
                .executable
                .function(*function)
                .map_err(|_| Incomplete::InvalidState)?;
            for (_, block) in definition.blocks() {
                for statement in block.statements() {
                    self.work.spend()?;
                    if origin.kind == OriginKind::Statement
                        && (contract::statement_span(statement) == origin.span
                            || matches!(statement,Statement::BindResult{pattern_origin,..} if *pattern_origin==origin.span))
                    {
                        return Ok(());
                    }
                    if matches!(statement,Statement::ReplaceOwned{origin:canonical,..} if *canonical==origin)
                    {
                        return Ok(());
                    }
                }
            }
            if let Some(flow) = &definition.temporaries {
                for region in &flow.regions {
                    self.work.spend()?;
                    if [region.origin, region.retirement, region.publication].contains(&origin) {
                        return Ok(());
                    }
                }
                for site in &flow.sites {
                    self.work.spend()?;
                    if [site.origin, site.transfer, site.cleanup].contains(&origin) {
                        return Ok(());
                    }
                }
            }
            if let Some(flow) = &definition.cleanup {
                for block in &flow.blocks {
                    self.work.spend()?;
                    if block
                        .enter
                        .is_some_and(|(_, canonical)| canonical == origin)
                        || block.exit_origin == Some(origin)
                    {
                        return Ok(());
                    }
                    for initialization in &block.initialize {
                        self.work.spend()?;
                        if initialization.origin == origin {
                            return Ok(());
                        }
                    }
                }
            }
        }
        Err(Incomplete::InvalidState)
    }
    fn origin(&mut self) -> Valid<Span> {
        match self.take()? {
            Record::Origin(s) => {
                self.span(s)?;
                Ok(s)
            }
            _ => Err(Incomplete::InvalidState),
        }
    }
    fn declaration(
        &mut self,
        k: Key,
        a: u64,
        b: u64,
        parent: Option<Key>,
        ty: Option<ValueType>,
        unique: bool,
    ) -> Valid<usize> {
        if let Some(p) = parent {
            self.scratch.link(Link::Reference(p))?;
        }
        self.scratch.node(
            Node {
                key: k,
                a,
                b,
                parent,
                ty,
                stamp: self.stamp,
                status: 0,
                born: false,
                edge: None,
                block: 0,
                statement: 0,
                declared: if unique { self.stamp } else { usize::MAX },
                payload: None,
                child: None,
                tag: 0,
                origin: None,
            },
            unique,
            self.work,
        )
    }
    fn reference(&mut self, k: Key) -> Valid {
        self.scratch.link(Link::Reference(k))
    }
    fn owner(&mut self, k: Key, role: u8) -> Valid {
        self.scratch.link(Link::Owner(k, role))
    }
    fn node(&mut self, k: Key) -> Valid<Node> {
        let index = self
            .scratch
            .find(k, self.work)?
            .ok_or(Incomplete::InvalidState)?;
        Ok(self.scratch.nodes[index])
    }
    fn function(&mut self, frame: u64) -> Valid<FunctionId> {
        Ok(FunctionId(self.node(key(Kind::Frame, frame))?.a as usize))
    }
    fn place(&mut self, frame: u64, place: Place) -> Valid<ValueType> {
        let f = self.function(frame)?;
        let p = &self.contract.executable.program;
        match place {
            Place::Local(id) => {
                let l = p.locals().get(id.0).ok_or(Incomplete::InvalidState)?;
                require(l.function == f && l.id == id)?;
                Ok(l.ty)
            }
            Place::Parameter(id) => {
                let parameter = p.parameters().get(id.0).ok_or(Incomplete::InvalidState)?;
                require(parameter.function == f && parameter.id == id)?;
                Ok(match parameter.ty {
                    hir::ParameterType::Value(t) => t,
                    hir::ParameterType::Range(t) => ValueType::Range(t),
                    hir::ParameterType::MutableRecord(t) => {
                        ValueType::MutableRef(ReferentType::Record(t))
                    }
                })
            }
        }
    }
    fn expected(&mut self, value: ValueInfo, ty: ValueType) -> Valid {
        if let Some(actual) = value.ty {
            require(actual == ty)
        } else if let Some(k) = value.handle {
            self.scratch.link(Link::Expected(k, ty))
        } else {
            Err(Incomplete::InvalidState)
        }
    }
    fn optional_value(&mut self, cleanup: bool) -> Valid {
        match self.take()? {
            Record::Absent => Ok(()),
            Record::Payload => {
                self.held_value(cleanup)?;
                Ok(())
            }
            _ => Err(Incomplete::InvalidState),
        }
    }
    fn add_storage(&mut self, bytes: usize) -> Valid {
        self.storage = self
            .storage
            .checked_add(bytes)
            .ok_or(Incomplete::InvalidState)?;
        Ok(())
    }
    fn capacity(&mut self, count: u64, unit: usize) -> Valid {
        let bytes = usize::try_from(count)
            .ok()
            .and_then(|n| n.checked_mul(unit))
            .ok_or(Incomplete::InvalidState)?;
        self.add_storage(bytes)
    }
    fn held_value(&mut self, cleanup: bool) -> Valid<ValueInfo> {
        self.held = self.held.checked_add(1).ok_or(Incomplete::InvalidState)?;
        let value = self.value(0, cleanup)?;
        if let Some(reference) = value.reference {
            self.scratch.link(Link::Borrow(
                key(Kind::Frame, reference.frame),
                reference.place,
                reference.kind,
            ))?;
        }
        self.add_storage(value.extra)?;
        Ok(value)
    }
    fn stored_value(&mut self) -> Valid<ValueInfo> {
        self.held = self.held.checked_add(1).ok_or(Incomplete::InvalidState)?;
        let value = self.value(0, false)?;
        self.add_storage(value.extra)?;
        Ok(value)
    }
    fn value(&mut self, depth: usize, cleanup: bool) -> Valid<ValueInfo> {
        if depth >= self.lineage {
            return Err(Incomplete::Lineage);
        }
        let mut info = ValueInfo {
            ty: None,
            handle: None,
            extra: 0,
            reference: None,
        };
        match self.take()? {
            Record::Bool(_) => info.ty = Some(ValueType::Bool),
            Record::Range(id, value) => {
                let range = self
                    .contract
                    .executable
                    .program
                    .ranges()
                    .get(id.0)
                    .ok_or(Incomplete::InvalidState)?;
                require(range.id == id && range.min <= value && value <= range.max)?;
                info.ty = Some(ValueType::Range(id));
            }
            Record::Raw(_) | Record::NoValue => (),
            Record::Reference(kind, referent, frame, place) => {
                info.reference = Some(references::ReferenceValue {
                    kind,
                    referent,
                    frame,
                    place,
                });
                let target = self.place(frame, place)?;
                require(target == referent.value_type())?;
                info.ty = Some(match kind {
                    BorrowKind::Shared => ValueType::SharedRef(referent),
                    BorrowKind::Mutable => ValueType::MutableRef(referent),
                });
            }
            Record::Meta(Part::Record, d) => {
                self.shape(&d, 3)?;
                require(d[2] <= 1)?;
                let id = hir::RecordId(d[0] as usize);
                let record = self
                    .contract
                    .executable
                    .program
                    .records()
                    .get(id.0)
                    .ok_or(Incomplete::InvalidState)?;
                let unit = self.contract.schedule().machine[if d[2] == 0 { 5 } else { 4 }];
                info.extra = usize::try_from(d[1])
                    .ok()
                    .and_then(|n| n.checked_mul(unit))
                    .ok_or(Incomplete::InvalidState)?;
                let mut count = 0;
                let mut previous = None;
                while self.is_meta(Part::Field) {
                    let field = self.meta(Part::Field)?;
                    self.shape(&field, 1)?;
                    require(previous.map_or(true, |p| field[0] > p))?;
                    previous = Some(field[0]);
                    let row = self
                        .contract
                        .executable
                        .program
                        .fields()
                        .get(field[0] as usize)
                        .ok_or(Incomplete::InvalidState)?;
                    require(row.record == id)?;
                    let expected = row.ty;
                    let value = self.value(depth + 1, cleanup)?;
                    if d[2] == 0 {
                        require(matches!(value.ty, Some(ValueType::Range(_))))?;
                    }
                    info.extra = info
                        .extra
                        .checked_add(value.extra)
                        .ok_or(Incomplete::InvalidState)?;
                    self.expected(value, expected)?;
                    count += 1;
                }
                require(count as u64 <= d[1])?;
                if !cleanup {
                    require(count == record.fields.len())?;
                }
                self.end()?;
                info.ty = Some(ValueType::Record(id));
            }
            Record::Meta(Part::ResultChain, head) => {
                self.shape(&head, 1)?;
                require(self.delivered)?;
                let d = self.meta(Part::ResultLayer)?;
                self.shape(&d, 2)?;
                let outer = hir::ResultTypeId(d[0] as usize);
                let mut layer = d;
                let mut layers = 0;
                loop {
                    self.work.spend()?;
                    layers += 1;
                    require(layers <= 32)?;
                    let definition = self
                        .contract
                        .executable
                        .program
                        .result_type(hir::ResultTypeId(layer[0] as usize))
                        .ok_or(Incomplete::InvalidState)?;
                    require(layer[1] <= 1)?;
                    let ty = if layer[1] == 0 {
                        definition.success
                    } else {
                        definition.failure
                    };
                    if let ValueType::Result(child) = ty {
                        require(self.take()? == Record::Absent)?;
                        layer = self.meta(Part::ResultLayer)?;
                        self.shape(&layer, 2)?;
                        require(layer[0] == child.0 as u64)?;
                    } else {
                        let value = self.value(depth + 1, false)?;
                        self.expected(value, ty)?;
                        break;
                    }
                }
                require(layers as u64 <= head[0])?;
                self.end()?;
                info.ty = Some(ValueType::Result(outer));
            }
            Record::Meta(part, d) => {
                match part {
                    Part::ResultHandle => {
                        self.shape(&d, 1)?;
                        info.handle = Some(key(Kind::Result, d[0]));
                    }
                    Part::TemporaryHandle => {
                        self.shape(&d, 2)?;
                        info.handle = Some(Key(Kind::Owner, d[0], d[1]));
                    }
                    Part::SensorHandle => {
                        self.shape(&d, 2)?;
                        let catalog = self
                            .contract
                            .executable
                            .trusted
                            .as_ref()
                            .ok_or(Incomplete::InvalidState)?;
                        require(d[0] == catalog.catalog.sensor.0 as u64)?;
                        info.ty = Some(ValueType::Resource(catalog.catalog.sensor));
                        info.handle = Some(key(Kind::Sensor, d[1]));
                    }
                    Part::Leaf => {
                        self.shape(&d, 3)?;
                        let leaf = self
                            .contract
                            .executable
                            .program
                            .resources
                            .leaves
                            .get(d[0] as usize)
                            .ok_or(Incomplete::InvalidState)?;
                        require(leaf.record.0 as u64 == d[1])?;
                        info.ty = Some(ValueType::Record(leaf.record));
                        let identity = key(Kind::Leaf, d[2]);
                        if self.scratch.find(identity, self.work)?.is_none() {
                            // The actual leaf can reach its value destination
                            // before its acquisition audit row is committed.
                            // Only the sealed private primitive licenses this
                            // pending birth; the observer creates no resource.
                            require(self.leaf_birth.is_none())?;
                            let mut permitted = false;
                            for operation in &self.contract.executable.program.resources.operations
                            {
                                self.work.spend()?;
                                if Some(operation.function) == self.action_callee
                                    && matches!(operation.kind, hir::resources::OperationKind::Acquire(resource) if resource.0 as u64 == d[0])
                                {
                                    permitted = true;
                                }
                            }
                            require(permitted)?;
                            let at = self.declaration(identity, 0, 0, None, None, false)?;
                            self.scratch.nodes[at].born = true;
                            self.leaf_birth = Some(d[2]);
                        }
                        info.handle = Some(identity);
                    }
                    _ => return Err(Incomplete::InvalidState),
                }
                if let Some(k) = info.handle {
                    self.reference(k)?;
                    self.owner(k, u8::from(cleanup))?;
                }
            }
            _ => return Err(Incomplete::InvalidState),
        }
        Ok(info)
    }
    fn expression(&mut self, frame: u64) -> Valid<usize> {
        let Record::Expression(index) = self.take()? else {
            return Err(Incomplete::InvalidState);
        };
        let site = self
            .contract
            .sites()
            .get(index)
            .ok_or(Incomplete::InvalidState)?;
        require(site.role == contract::Role::Expression && site.function == self.function(frame)?)?;
        Ok(index)
    }
    fn public_record(
        &mut self,
        id: hir::RecordId,
        fields: &[(hir::FieldId, RangeValue)],
        capacity: usize,
    ) -> Valid {
        let d = self.meta(Part::Record)?;
        self.shape(&d, 3)?;
        require(d[0] == id.0 as u64 && d[1] == capacity as u64 && d[2] == 0)?;
        let definition = self
            .contract
            .executable
            .program
            .records()
            .get(id.0)
            .ok_or(Incomplete::InvalidState)?;
        require(definition.fields.len() == fields.len())?;
        for field in &definition.fields {
            let mut actual = None;
            for (candidate, value) in fields {
                self.work.spend()?;
                if candidate == field {
                    require(actual.is_none())?;
                    actual = Some(value);
                }
            }
            let value = actual.ok_or(Incomplete::InvalidState)?;
            let row = self.meta(Part::Field)?;
            self.shape(&row, 1)?;
            require(row[0] == field.0 as u64)?;
            require(self.take()? == Record::Range(value.ty, value.value))?;
        }
        self.end()
    }
    fn public_value(&mut self, value: &RuntimeValue) -> Valid {
        match value {
            RuntimeValue::Bool(value) => require(self.take()? == Record::Bool(*value)),
            RuntimeValue::Range(value) => {
                require(self.take()? == Record::Range(value.ty, value.value))
            }
            RuntimeValue::Record { record, fields } => {
                self.public_record(*record, fields, fields.capacity())
            }
            RuntimeValue::Result(layers) => {
                let head = self.meta(Part::ResultChain)?;
                self.shape(&head, 1)?;
                require(head[0] == layers.capacity() as u64)?;
                for layer in layers {
                    self.work.spend()?;
                    let d = self.meta(Part::ResultLayer)?;
                    self.shape(&d, 2)?;
                    require(
                        d[0] == layer.ty.0 as u64
                            && d[1] == u64::from(layer.tag == hir::ResultTag::Error),
                    )?;
                    match &layer.payload {
                        None => require(self.take()? == Record::Absent)?,
                        Some(ResultPayload::Bool(value)) => {
                            require(self.take()? == Record::Bool(*value))?
                        }
                        Some(ResultPayload::Range(value)) => {
                            require(self.take()? == Record::Range(value.ty, value.value))?
                        }
                        Some(ResultPayload::Record { record, fields }) => {
                            self.public_record(*record, fields, fields.capacity())?
                        }
                    }
                }
                self.end()
            }
        }
    }
    fn fields(&mut self, frame: u64) -> Valid {
        while self.is_meta(Part::Initializer) {
            let d = self.meta(Part::Initializer)?;
            self.shape(&d, 1)?;
            require((d[0] as usize) < self.contract.executable.program.fields().len())?;
            self.expression(frame)?;
        }
        self.end()
    }
    fn task(&mut self, executing: bool) -> Valid {
        let Record::Continuation(frame) = self.take()? else {
            return Err(Incomplete::InvalidState);
        };
        self.reference(key(Kind::Frame, frame))?;
        require(self.node(key(Kind::Frame, frame))?.stamp == self.stamp)?;
        let d = self.meta(Part::Task)?;
        if executing {
            self.action_frame = Some(frame);
            self.action_plan = if d[0] == 22 {
                Some(d[1] as usize)
            } else {
                None
            };
            self.leaf_birth = None;
            self.action_callee = None;
            self.action_callsite = None;
        }
        let count = match d[0] {
            0 | 6 | 7 | 11 | 14 | 15 | 23 | 24 | 25 => 1,
            1 | 4 | 8 | 9 | 12 | 20 => 2,
            3 | 10 | 13 | 17 | 18 | 19 => 3,
            2 | 5 | 16 | 21 | 22 => 4,
            _ => return Err(Incomplete::InvalidState),
        };
        self.shape(&d, count)?;
        let function = self.function(frame)?;
        let definition = self
            .contract
            .executable
            .function(function)
            .map_err(|_| Incomplete::InvalidState)?;
        match d[0] {
            1 | 2 | 5 | 8 => {
                require(d[1] > 0 && d[1] <= ExecutionLimits::MAX.expression_depth as u64 + 1)?
            }
            9 => require((d[1] as usize) < self.contract.executable.program.records().len())?,
            10 => {
                let callee = self
                    .contract
                    .executable
                    .program
                    .functions()
                    .get(d[1] as usize)
                    .and_then(|f| f.as_ordinary())
                    .ok_or(Incomplete::InvalidState)?;
                require(callee.parameters.len() as u64 == d[2])?;
                let Record::CallSite(callsite) = self.take()? else {
                    return Err(Incomplete::InvalidState);
                };
                let mut found = false;
                for (expression, site) in self.contract.expressions() {
                    self.work.spend()?;
                    if self.contract.sites()[*site].function == function
                        && expression.span == callsite
                        && matches!(&expression.kind,ExprKind::Call{function:target,..} if target.0 as u64==d[1])
                    {
                        found = true;
                        break;
                    }
                }
                if !found {
                    for (_, body) in definition.blocks() {
                        for statement in body.statements() {
                            self.work.spend()?;
                            if matches!(statement, Statement::CallNoValue {function: target, span, ..} if target.0 as u64 == d[1] && *span == callsite)
                            {
                                found = true;
                            }
                        }
                    }
                }
                require(found)?;
                if executing {
                    self.action_callee = Some(callee.id);
                    self.action_callsite = Some(callsite);
                }
            }
            13 => {
                let control = self.node(key(Kind::Frame, frame))?;
                let body = definition
                    .blocks()
                    .nth(control.block)
                    .map(|(_, b)| b)
                    .ok_or(Incomplete::InvalidState)?;
                let Terminator::Branch {
                    then_target,
                    else_target,
                    ..
                } = body.terminator()
                else {
                    return Err(Incomplete::InvalidState);
                };
                require(
                    then_target.0 as u64 == d[1]
                        && else_target.0 as u64 == d[2]
                        && control.statement == body.statements().len(),
                )?;
            }
            21 => {
                require((d[1] as usize) < self.contract.executable.program.result_types().len())?;
                let control = self.node(key(Kind::Frame, frame))?;
                let body = definition
                    .blocks()
                    .nth(control.block)
                    .map(|(_, b)| b)
                    .ok_or(Incomplete::InvalidState)?;
                let (result, yes, no) = match body.terminator() {
                    Terminator::Match {
                        result,
                        ok_target,
                        error_target,
                        ..
                    } => (*result, *ok_target, *error_target),
                    Terminator::Propagate {
                        operation,
                        ok_target,
                        error_target,
                        ..
                    } => (operation.inner, *ok_target, *error_target),
                    _ => return Err(Incomplete::InvalidState),
                };
                require(result.0 as u64 == d[1] && yes.0 as u64 == d[2] && no.0 as u64 == d[3])?;
            }
            22 => {
                let approved = self
                    .contract
                    .executable
                    .trusted
                    .as_ref()
                    .ok_or(Incomplete::InvalidState)?;
                let plan = approved
                    .invocations
                    .get(d[1] as usize)
                    .ok_or(Incomplete::InvalidState)?;
                require(plan.function == function)?;
            }
            23..=25 => require(self.contract.executable.trusted.is_some())?,
            _ => (),
        }
        match d[0] {
            1 | 2 | 5 | 8 => {
                if d[0] == 5 || d[0] == 8 {
                    require(matches!(
                        self.take()?,
                        Record::Binary(BinaryOp::And | BinaryOp::Or)
                    ))?;
                }
                let index = self.expression(frame)?;
                if executing && matches!(d[0], 1 | 2) {
                    self.reference_expression_use(frame, index)?;
                }
            }
            7 => {
                require(matches!(self.take()?, Record::Binary(_)))?;
                require(matches!(self.take()?, Record::ExprType(_)))?;
            }
            9 | 16 | 18 | 19 => self.fields(frame)?,
            11 => {
                let Record::Destination(at, place, field) = self.take()? else {
                    return Err(Incomplete::InvalidState);
                };
                self.place(at, place)?;
                if let Some((record, id)) = field {
                    require(
                        self.contract
                            .executable
                            .program
                            .fields()
                            .get(id.0)
                            .is_some_and(|f| f.record == record),
                    )?;
                }
            }
            _ => (),
        }
        if executing && d[0] == 0 {
            self.reference_write_use(frame)?;
        }
        for k in task_keys(d) {
            self.reference(k)?;
        }
        self.end()
    }
    fn invocation(&mut self, id: u64, plan: usize, frame: Option<u64>) -> Valid<usize> {
        let approved = self
            .contract
            .executable
            .trusted
            .as_ref()
            .ok_or(Incomplete::InvalidState)?;
        let p = approved
            .invocations
            .get(plan)
            .ok_or(Incomplete::InvalidState)?;
        let parent = if let Some(index) = self.scratch.find(key(Kind::Invocation, id), self.work)? {
            self.scratch.nodes[index].parent
        } else {
            require(self.action_plan == Some(plan))?;
            let f = frame
                .or(self.action_frame)
                .ok_or(Incomplete::InvalidState)?;
            require(self.function(f)? == p.function)?;
            Some(key(Kind::Frame, f))
        };
        if let Some(frame) = frame {
            require(parent == Some(key(Kind::Frame, frame)))?;
        }
        self.declaration(
            key(Kind::Invocation, id),
            p.operation.0 as u64,
            plan as u64,
            parent,
            None,
            false,
        )
    }
    fn trusted_state(&mut self) -> Valid {
        let d = self.meta(Part::TrustedState)?;
        self.shape(&d, 7)?;
        require(d[0] != 0 && d[1] == self.contract.entry().0 as u64 && d[2] <= d[3])?;
        if let Some(realm) = self.realm {
            require(realm == d[0])?;
        } else {
            self.realm = Some(d[0]);
        }
        self.declaration(key(Kind::Realm, d[0]), 0, 0, None, None, false)?;
        let units = self.contract.schedule();
        self.add_storage(units.trusted[0])?;
        self.capacity(d[3], units.trusted[1])?;
        self.capacity(d[4], units.trusted[2])?;
        self.capacity(d[5], units.trusted[3])?;
        let retained = self.meta(Part::TrustedRetained)?;
        self.shape(&retained, 4)?;
        require(retained[0] <= 2 && retained[1] <= 3)?;
        require(
            d[6] as usize
                == self
                    .limits
                    .trace_depth
                    .checked_mul(units.machine[6])
                    .ok_or(Incomplete::InvalidState)?,
        )?;
        let unit = match retained[1] {
            0 => {
                require(retained[2] == 0)?;
                0
            }
            1 => units.machine[6],
            2 => units.machine[7],
            3 => units.machine[5],
            _ => unreachable!(),
        };
        let extra = (retained[2] as usize)
            .checked_mul(unit)
            .and_then(|n| {
                (retained[3] as usize)
                    .checked_mul(units.machine[6])
                    .and_then(|d| n.checked_add(d))
            })
            .ok_or(Incomplete::InvalidState)?;
        self.add_storage((d[6] as usize).max(extra))?;
        let approved = self
            .contract
            .executable
            .trusted
            .as_ref()
            .ok_or(Incomplete::InvalidState)?;
        let mut productions = 0;
        while self.is_meta(Part::Production) {
            let p = self.meta(Part::Production)?;
            self.shape(&p, 7)?;
            require(p[1] == d[0] && p[5] <= 1)?;
            let plan = approved
                .invocations
                .get(p[3] as usize)
                .ok_or(Incomplete::InvalidState)?;
            self.invocation(p[4], p[3] as usize, None)?;
            let index = self.declaration(
                key(Kind::Production, p[0]),
                p[3],
                p[2],
                Some(key(Kind::Invocation, p[4])),
                Some(ValueType::Result(plan.result)),
                true,
            )?;
            self.scratch.nodes[index].born = true;
            self.scratch.nodes[index].status = p[5] as u8;
            self.scratch.nodes[index].edge = (p[6] != ABSENT).then_some(key(Kind::Sensor, p[6]));
            self.reference(key(Kind::Result, p[2]))?;
            let cell = self.node(key(Kind::Result, p[2]))?;
            let (payload, end) = cell.payload.ok_or(Incomplete::InvalidState)?;
            if let Some(Record::Range(ty, value)) = self.peek() {
                require(p[6] == ABSENT)?;
                self.response_value(p[4], p[3] as usize, p[5], ty, value)?;
                require(end == payload + 1 && self.records[payload] == Record::Range(ty, value))?;
                let expected = self
                    .contract
                    .executable
                    .program
                    .result_payload(
                        plan.result,
                        if p[5] == 0 {
                            hir::ResultTag::Ok
                        } else {
                            hir::ResultTag::Error
                        },
                    )
                    .ok_or(Incomplete::InvalidState)?;
                let v = self.value(0, false)?;
                self.expected(v, expected)?;
                if p[5] == 1 {
                    let operation = approved
                        .catalog
                        .operation(plan.operation)
                        .ok_or(Incomplete::InvalidState)?;
                    require((0..8).contains(&value) && operation.errors & (1u8 << value) != 0)?;
                }
                if plan.completion.is_some() {
                    require(
                        (p[5] == 0 && ty == approved.catalog.finish_receipt && value == 1)
                            || (p[5] == 1 && ty == approved.catalog.error && value == 3),
                    )?;
                }
            } else {
                require(self.take()? == Record::Absent && p[6] != ABSENT)?;
                if let Some(response) = self.recorded_response(p[4], p[3] as usize)? {
                    require(
                        response == replay::Response::Open(approved.catalog.sensor) && p[5] == 0,
                    )?;
                }
                let Record::Meta(Part::SensorHandle, active) = self.records[payload] else {
                    return Err(Incomplete::InvalidState);
                };
                require(
                    end == payload + 1
                        && active[0] == approved.catalog.sensor.0 as u64
                        && active[1] == p[6],
                )?;
                self.reference(key(Kind::Sensor, p[6]))?;
            }
            if self.is_meta(Part::Token) {
                let t = self.meta(Part::Token)?;
                self.shape(&t, 2)?;
                require(t[0] == d[0] && t[1] == p[6])?;
                let n = self.declaration(
                    key(Kind::Sensor, t[1]),
                    0,
                    0,
                    Some(key(Kind::Realm, t[0])),
                    Some(ValueType::Resource(approved.catalog.sensor)),
                    true,
                )?;
                self.scratch.nodes[n].status = 1;
                self.scratch.nodes[n].born = true;
            }
            self.end()?;
            productions += 1;
        }
        require(productions <= d[4])?;
        if self.is_meta(Part::PendingReceipt) {
            self.pending_states += 1;
            let receipt = self.meta(Part::PendingReceipt)?;
            self.shape(&receipt, 3)?;
            require(receipt[2] == 255)?;
            let address = self.model_host.ok_or(Incomplete::InvalidState)?;
            require(
                address.site == replay::Site::Invocation(receipt[1] as usize)
                    && matches!(
                        address.phase,
                        replay::Phase::HandoffAccepted
                            | replay::Phase::BeforeAttempt
                            | replay::Phase::Attempt
                    ),
            )?;
            let control = self.control.ok_or(Incomplete::InvalidState)?;
            require(
                control.raw_for_birth(replay::Birth {
                    plan: receipt[1] as usize,
                    activation: address.activation,
                    occurrence: address.occurrence,
                }) == Some(receipt[0]),
            )?;
            self.invocation(receipt[0], receipt[1] as usize, None)?;
            require(self.take()? == Record::Absent)?;
            self.end()?;
        }
        if self.is_meta(Part::Receipt) {
            self.pending_states += 1;
            let r = self.meta(Part::Receipt)?;
            self.shape(&r, 3)?;
            require(r[2] <= 1)?;
            let plan = approved
                .invocations
                .get(r[1] as usize)
                .ok_or(Incomplete::InvalidState)?;
            self.invocation(r[0], r[1] as usize, None)?;
            let expected = self
                .contract
                .executable
                .program
                .result_payload(
                    plan.result,
                    if r[2] == 0 {
                        hir::ResultTag::Ok
                    } else {
                        hir::ResultTag::Error
                    },
                )
                .ok_or(Incomplete::InvalidState)?;
            if self.is_meta(Part::Token) {
                if let Some(response) = self.recorded_response(r[0], r[1] as usize)? {
                    require(
                        response == replay::Response::Open(approved.catalog.sensor) && r[2] == 0,
                    )?;
                }
                let t = self.meta(Part::Token)?;
                self.shape(&t, 2)?;
                require(t[0] == d[0] && expected == ValueType::Resource(approved.catalog.sensor))?;
                let n = self.declaration(
                    key(Kind::Sensor, t[1]),
                    0,
                    0,
                    Some(key(Kind::Realm, t[0])),
                    Some(expected),
                    true,
                )?;
                self.scratch.nodes[n].status = 2;
                self.scratch.nodes[n].born = true;
            } else {
                let Some(Record::Range(ty, number)) = self.peek() else {
                    return Err(Incomplete::InvalidState);
                };
                self.response_value(r[0], r[1] as usize, r[2], ty, number)?;
                if r[2] == 1 {
                    let Some(Record::Range(_, code)) = self.peek() else {
                        return Err(Incomplete::InvalidState);
                    };
                    let operation = approved
                        .catalog
                        .operation(plan.operation)
                        .ok_or(Incomplete::InvalidState)?;
                    require((0..8).contains(&code) && operation.errors & (1u8 << code) != 0)?;
                }
                let v = self.value(0, false)?;
                self.expected(v, expected)?;
            }
            self.end()?;
        }
        if self.is_meta(Part::Completion) {
            self.pending_states += 1;
            let p = self.meta(Part::Completion)?;
            self.shape(&p, 7)?;
            require(p[6] <= 7)?;
            let plan = approved
                .invocations
                .get(p[2] as usize)
                .ok_or(Incomplete::InvalidState)?;
            require(plan.completion.is_some())?;
            self.invocation(p[1], p[2] as usize, Some(p[0]))?;
            self.reference(key(Kind::Frame, p[0]))?;
            self.reference(Key(Kind::Owner, p[3], p[4]))?;
            self.reference(key(Kind::Sensor, p[5]))?;
            if self.is_meta(Part::ResultTicket) {
                let t = self.meta(Part::ResultTicket)?;
                self.shape(&t, 3)?;
                require(t[1] == 2 && p[6] <= 2)?;
                self.declaration(
                    key(Kind::Result, t[0]),
                    plan.result.0 as u64,
                    plan.function.0 as u64,
                    None,
                    Some(ValueType::Result(plan.result)),
                    false,
                )?;
                self.declaration(
                    key(Kind::Production, t[2]),
                    p[2],
                    t[0],
                    Some(key(Kind::Invocation, p[1])),
                    Some(ValueType::Result(plan.result)),
                    false,
                )?;
            } else {
                require(self.take()? == Record::Absent)?;
            }
            let result = self.meta(Part::CompletionOutcome)?;
            self.shape(&result, 1)?;
            if result[0] != ABSENT {
                require(p[6] >= 3)?;
                self.owner(key(Kind::Result, result[0]), 3)?;
                self.scratch.link(Link::Completion(
                    key(Kind::Result, result[0]),
                    key(Kind::Invocation, p[1]),
                    p[2] as usize,
                ))?;
            }
            self.optional_value(false)?;
            self.end()?;
        }
        for node in &mut self.scratch.nodes {
            self.work.spend()?;
            if node.key.0 == Kind::Invocation {
                node.status = 0;
                node.tag = 255;
                node.statement = 0;
            }
            if node.key.0 == Kind::Sensor {
                node.statement = 0;
            }
        }
        self.trusted_count = 0;
        while let Some(Record::TrustedEvent(event)) = self.peek() {
            self.take()?;
            if self.trusted_count < self.scratch.trusted.len() {
                require(self.scratch.trusted[self.trusted_count] == event)?;
            } else {
                if self.scratch.trusted.len() == self.scratch.cap {
                    return Err(Incomplete::Records);
                }
                self.scratch.trusted.push(event);
            }
            self.trusted_count += 1;
            match event {
                trusted::Event::Attempt(id, operation) => {
                    let at = self
                        .scratch
                        .find(key(Kind::Invocation, id), self.work)?
                        .ok_or(Incomplete::InvalidState)?;
                    let node = &mut self.scratch.nodes[at];
                    require(node.a == operation.0 as u64 && node.status == 0)?;
                    node.born = true;
                    node.status = 1;
                }
                trusted::Event::Received(id, tag) => {
                    let at = self
                        .scratch
                        .find(key(Kind::Invocation, id), self.work)?
                        .ok_or(Incomplete::InvalidState)?;
                    let node = &mut self.scratch.nodes[at];
                    require(tag <= 1 && node.status == 1)?;
                    node.status = 2;
                    node.tag = tag;
                }
                trusted::Event::Published(id, tag) | trusted::Event::FinishProtected(id, tag) => {
                    let at = self
                        .scratch
                        .find(key(Kind::Invocation, id), self.work)?
                        .ok_or(Incomplete::InvalidState)?;
                    let node = self.scratch.nodes[at];
                    let completion = approved
                        .invocations
                        .get(node.b as usize)
                        .ok_or(Incomplete::InvalidState)?
                        .completion
                        .is_some();
                    let protected = matches!(event, trusted::Event::FinishProtected(..));
                    require(node.tag == u8::from(tag == hir::ResultTag::Error))?;
                    require(if protected {
                        completion && node.status == 2
                    } else if completion {
                        node.status == 3
                    } else {
                        node.status == 2
                    })?;
                    self.scratch.nodes[at].status = if protected { 3 } else { 4 };
                }
                trusted::Event::FinishPrefix(id, prefix) => {
                    let at = self
                        .scratch
                        .find(key(Kind::Invocation, id), self.work)?
                        .ok_or(Incomplete::InvalidState)?;
                    let node = self.scratch.nodes[at];
                    require(
                        approved
                            .invocations
                            .get(node.b as usize)
                            .ok_or(Incomplete::InvalidState)?
                            .completion
                            .is_some()
                            && node.status == 1
                            && node.statement == 0
                            && prefix == 1,
                    )?;
                    self.scratch.nodes[at].statement = 1;
                }
                trusted::Event::ReleaseAttempt(id, operation) => {
                    require(operation == approved.catalog.resource.release)?;
                    let at = self
                        .scratch
                        .find(key(Kind::Sensor, id), self.work)?
                        .ok_or(Incomplete::InvalidState)?;
                    require(self.scratch.nodes[at].statement == 0)?;
                    self.scratch.nodes[at].statement = 1;
                }
                trusted::Event::ReleaseComplete(id) | trusted::Event::ReleaseFailure(id) => {
                    let at = self
                        .scratch
                        .find(key(Kind::Sensor, id), self.work)?
                        .ok_or(Incomplete::InvalidState)?;
                    require(self.scratch.nodes[at].statement == 1)?;
                    self.scratch.nodes[at].statement =
                        if matches!(event, trusted::Event::ReleaseComplete(_)) {
                            2
                        } else {
                            3
                        };
                }
            }
        }
        require(
            self.trusted_count == self.scratch.trusted.len() && self.trusted_count as u64 <= d[5],
        )?;
        Ok(())
    }
    fn state(&mut self, which: u64) -> Valid {
        let d = self.meta(Part::State)?;
        require(d[0] == which)?;
        let units = self.contract.schedule();
        match which {
            0 => {
                self.shape(&d, 7)?;
                require(d[6] <= 1)?;
                self.add_storage(units.cleanup[0])?;
                for (i, u) in [
                    (1, units.cleanup[1]),
                    (2, units.cleanup[2]),
                    (3, units.cleanup[5]),
                    (4, units.machine[2]),
                    (5, units.cleanup[8]),
                ] {
                    self.capacity(d[i], u)?;
                }
                while self.is_meta(Part::ResourceFrame) {
                    self.pending_states += 1;
                    let f = self.meta(Part::ResourceFrame)?;
                    self.shape(&f, 4)?;
                    require(f[1] <= 1)?;
                    self.reference(key(Kind::Frame, f[0]))?;
                    self.capacity(f[2], units.cleanup[3])?;
                    self.capacity(f[3], units.cleanup[6])?;
                    let function = self.function(f[0])?;
                    let flow = self
                        .contract
                        .executable
                        .function(function)
                        .map_err(|_| Incomplete::InvalidState)?
                        .cleanup
                        .as_ref()
                        .ok_or(Incomplete::InvalidState)?;
                    let mut count = 0;
                    let mut parent = None;
                    while self.is_meta(Part::Scope) {
                        let s = self.meta(Part::Scope)?;
                        self.shape(&s, 4)?;
                        require(s[0] == f[0])?;
                        let scope = flow
                            .scopes
                            .get(s[1] as usize)
                            .ok_or(Incomplete::InvalidState)?;
                        require(scope.parent.map(|id| id.0 as u64) == parent)?;
                        parent = Some(s[1]);
                        self.capacity(s[3], units.cleanup[4])?;
                        self.declaration(
                            key(Kind::Scope, s[2]),
                            s[1],
                            0,
                            Some(key(Kind::Frame, f[0])),
                            None,
                            true,
                        )?;
                        let mut initialized = 0;
                        while self.is_meta(Part::Generation) {
                            let g = self.meta(Part::Generation)?;
                            self.shape(&g, 4)?;
                            require(g[0] == s[2] && g[3] <= 1)?;
                            let local = hir::LocalId(g[1] as usize);
                            let mut member = false;
                            for owner in &scope.owners {
                                self.work.spend()?;
                                if *owner == local {
                                    member = true;
                                }
                            }
                            require(member)?;
                            let index = self.declaration(
                                key(Kind::Generation, g[2]),
                                g[1],
                                0,
                                Some(key(Kind::Scope, s[2])),
                                None,
                                true,
                            )?;
                            require(self.scratch.nodes[index].status <= g[3] as u8)?;
                            self.scratch.nodes[index].status = g[3] as u8;
                            initialized += 1;
                        }
                        require(initialized <= s[3])?;
                        count += 1;
                    }
                    require(count <= f[2])?;
                    count = 0;
                    while self.is_meta(Part::GenerationSlot) {
                        let g = self.meta(Part::GenerationSlot)?;
                        self.shape(&g, 3)?;
                        require(g[0] == f[0])?;
                        self.scratch.link(Link::Generation(
                            f[0],
                            hir::LocalId(g[1] as usize),
                            g[2],
                        ))?;
                        count += 1;
                    }
                    require(count <= f[3])?;
                }
                for holder in 0..3 {
                    let h = self.meta(Part::Holder)?;
                    self.shape(&h, 1)?;
                    require(h[0] == holder)?;
                    self.optional_value(holder != 0)?;
                    self.end()?;
                }
                let mut index = 0;
                while self.is_meta(Part::Holder) {
                    let h = self.meta(Part::Holder)?;
                    self.shape(&h, 2)?;
                    require(h[0] == 3 && h[1] == index)?;
                    self.held_value(true)?;
                    self.end()?;
                    index += 1;
                }
                require(index <= d[4])?;
                while self.is_meta(Part::PendingRecord) {
                    self.pending_states += 1;
                    let p = self.meta(Part::PendingRecord)?;
                    self.shape(&p, 8)?;
                    require(p[3] <= 1)?;
                    require((p[2] as usize) < self.contract.executable.program.records().len())?;
                    self.declaration(
                        key(Kind::Pending, p[0]),
                        p[2],
                        0,
                        Some(key(Kind::Frame, p[1])),
                        None,
                        true,
                    )?;
                    if p[4] != ABSENT {
                        self.reference(key(Kind::Temporary, p[4]))?;
                    }
                    if p[6] != ABSENT {
                        self.reference(key(Kind::Temporary, p[6]))?;
                    }
                    self.capacity(p[7], units.cleanup[7])?;
                    let mut count = 0;
                    while self.is_meta(Part::PendingField) {
                        let field = self.meta(Part::PendingField)?;
                        self.shape(&field, 1)?;
                        let row = self
                            .contract
                            .executable
                            .program
                            .fields()
                            .get(field[0] as usize)
                            .ok_or(Incomplete::InvalidState)?;
                        require(row.record.0 as u64 == p[2])?;
                        let ty = row.ty;
                        let value = self.held_value(false)?;
                        self.expected(value, ty)?;
                        count += 1;
                    }
                    require(count <= p[7])?;
                    self.end()?;
                }
                while self.is_meta(Part::Replacement) {
                    self.pending_states += 1;
                    let r = self.meta(Part::Replacement)?;
                    require(r[2] <= 1)?;
                    let place = if r[2] == 0 {
                        Place::Local(hir::LocalId(r[3] as usize))
                    } else {
                        Place::Parameter(hir::ParameterId(r[3] as usize))
                    };
                    require(
                        self.place(r[1], place)? == ValueType::Record(hir::RecordId(r[4] as usize)),
                    )?;
                    self.declaration(
                        key(Kind::Replacement, r[0]),
                        r[4],
                        r[3],
                        Some(key(Kind::Frame, r[1])),
                        None,
                        true,
                    )?;
                    self.reference(key(Kind::Scope, r[6]))?;
                    if r[7] != ABSENT {
                        self.reference(key(Kind::Generation, r[7]))?;
                    }
                    let phase = self.meta(Part::ReplacementState)?;
                    self.shape(&phase, 1)?;
                    require(phase[0] <= 4)?;
                    self.optional_value(false)?;
                    self.optional_value(true)?;
                    self.end()?;
                }
                self.leaf_count = 0;
                while let Some(Record::ResourceEvent(kind, id)) = self.peek() {
                    self.take()?;
                    require(kind <= 4)?;
                    let at = self.leaf_count;
                    if at < self.scratch.leaves.len() {
                        require(self.scratch.leaves[at] == (kind, id))?;
                    } else {
                        if self.scratch.leaves.len() == self.scratch.cap {
                            return Err(Incomplete::Records);
                        }
                        self.scratch.leaves.push((kind, id));
                    }
                    self.leaf_count += 1;
                    if kind == 4 {
                        self.reference(key(Kind::Frame, id))?;
                    } else {
                        let n = if kind == 0 {
                            self.declaration(key(Kind::Leaf, id), 0, 0, None, None, false)?
                        } else {
                            self.scratch
                                .find(key(Kind::Leaf, id), self.work)?
                                .ok_or(Incomplete::InvalidState)?
                        };
                        if kind == 0 {
                            self.scratch.nodes[n].born = true;
                            self.scratch.nodes[n].status = 0;
                        } else if kind == 2 {
                            self.scratch.nodes[n].status = 2;
                        }
                    }
                }
                require(
                    self.leaf_count == self.scratch.leaves.len() && self.leaf_count as u64 <= d[1],
                )?;
            }
            1 => {
                self.shape(&d, 4)?;
                self.add_storage(units.results[0])?;
                self.capacity(d[1], units.results[1])?;
                self.capacity(d[2], units.results[2])?;
                self.capacity(d[3], units.results[3])?;
                let mut count = 0;
                while self.is_meta(Part::ResultCell) {
                    let cell = self.meta(Part::ResultCell)?;
                    require(cell[2] <= 2 && cell[5] <= 1 && cell[7] <= 5)?;
                    let function = FunctionId(cell[1] as usize);
                    let ty = hir::ResultTypeId(cell[4] as usize);
                    let result = self
                        .contract
                        .executable
                        .program
                        .result_type(ty)
                        .ok_or(Incomplete::InvalidState)?;
                    let expected = if cell[5] == 0 {
                        result.success
                    } else {
                        result.failure
                    };
                    let index = self.declaration(
                        key(Kind::Result, cell[0]),
                        cell[4],
                        cell[1],
                        None,
                        Some(ValueType::Result(ty)),
                        true,
                    )?;
                    if self.scratch.nodes[index].born && self.scratch.nodes[index].status >= 4 {
                        require(self.scratch.nodes[index].status == cell[7] as u8)?;
                    }
                    self.scratch.nodes[index].status = cell[7] as u8;
                    self.scratch.nodes[index].block = cell[3] as usize;
                    self.scratch.nodes[index].statement = cell[2] as usize;
                    self.scratch.nodes[index].tag = cell[5] as u8;
                    self.scratch.nodes[index].born = true;
                    self.scratch.nodes[index].edge = if cell[6] == ABSENT {
                        None
                    } else {
                        Some(key(Kind::Result, cell[6]))
                    };
                    if cell[6] != ABSENT {
                        self.reference(key(Kind::Result, cell[6]))?;
                    }
                    let origin = self.origin()?;
                    self.scratch.nodes[index].origin = Some(origin);
                    if cell[2] == 0 {
                        let flow = self
                            .contract
                            .executable
                            .function(function)
                            .map_err(|_| Incomplete::InvalidState)?
                            .temporaries
                            .as_ref()
                            .ok_or(Incomplete::InvalidState)?;
                        let site = flow
                            .sites
                            .get(cell[3] as usize)
                            .ok_or(Incomplete::InvalidState)?;
                        require(site.ty == ExprType::Result(ty) && site.origin.span == origin)?;
                        require(site.children.len() == 1)?;
                        let child = flow
                            .sites
                            .get(site.children[0].0)
                            .ok_or(Incomplete::InvalidState)?;
                        require(
                            child.destination
                                == crate::mir::temporaries::Destination::ResultPayload(
                                    ty,
                                    if cell[5] == 0 {
                                        hir::ResultTag::Ok
                                    } else {
                                        hir::ResultTag::Error
                                    },
                                ),
                        )?;
                    } else if cell[2] == 1 {
                        let block = self
                            .contract
                            .executable
                            .function(function)
                            .map_err(|_| Incomplete::InvalidState)?
                            .blocks()
                            .nth(usize::try_from(cell[3]).map_err(|_| Incomplete::InvalidState)?)
                            .map(|(_, b)| b)
                            .ok_or(Incomplete::InvalidState)?;
                        let Terminator::ForwardError { operation } = block.terminator() else {
                            return Err(Incomplete::InvalidState);
                        };
                        require(
                            operation.outer == ty
                                && cell[5] == 1
                                && operation.syntax.phrase == origin,
                        )?;
                    } else {
                        self.reference(key(Kind::Production, cell[3]))?;
                        self.scratch.link(Link::ProductionCell(
                            key(Kind::Result, cell[0]),
                            key(Kind::Production, cell[3]),
                        ))?;
                    }
                    if cell[7] == 2 {
                        let f = self.meta(Part::ResultMatchFrame)?;
                        self.shape(&f, 1)?;
                        self.reference(key(Kind::Frame, f[0]))?;
                        self.origin()?;
                    }
                    match self.take()? {
                        Record::Absent => require(matches!(cell[7], 0 | 4 | 5))?,
                        Record::Payload => {
                            require(matches!(cell[7], 1..=3))?;
                            let begin = self.at;
                            let value = self.held_value(false)?;
                            if let Some((previous, end)) = self.scratch.nodes[index].payload {
                                require(end - previous == self.at - begin)?;
                                for offset in 0..end - previous {
                                    self.work.spend()?;
                                    require(
                                        self.records[previous + offset]
                                            == self.records[begin + offset],
                                    )?;
                                }
                            }
                            self.scratch.nodes[index].payload = Some((begin, self.at));
                            self.scratch.nodes[index].child =
                                value.handle.filter(|k| k.0 == Kind::Result);
                            if let Some(k) = value.handle {
                                require(k.0 != Kind::Owner)?;
                                if k.0 == Kind::Result {
                                    self.scratch
                                        .link(Link::PayloadParent(k, key(Kind::Result, cell[0])))?;
                                }
                            }
                            self.expected(value, expected)?;
                        }
                        _ => return Err(Incomplete::InvalidState),
                    }
                    self.end()?;
                    count += 1;
                }
                require(count <= d[1])?;
                let mut matches = 0;
                while self.is_meta(Part::ResultMatch) {
                    matches += 1;
                    let r = self.meta(Part::ResultMatch)?;
                    self.shape(&r, 2)?;
                    self.reference(key(Kind::Frame, r[0]))?;
                    self.owner(key(Kind::Result, r[1]), 2)?;
                }
                require(matches <= d[2])?;
                let mut inert = 0;
                while self.is_meta(Part::InertRecord) {
                    inert += 1;
                    self.pending_states += 1;
                    let r = self.meta(Part::InertRecord)?;
                    let index = self.declaration(
                        key(Kind::Staging, r[0]),
                        r[2],
                        0,
                        Some(key(Kind::Frame, r[1])),
                        None,
                        true,
                    )?;
                    self.staging_cursor(index, r[4] as usize)?;
                    require((r[2] as usize) < self.contract.executable.program.records().len())?;
                    if r[5] != ABSENT {
                        self.reference(key(Kind::Temporary, r[5]))?;
                    }
                    if r[7] != ABSENT {
                        self.reference(key(Kind::Temporary, r[7]))?;
                    }
                }
                require(inert <= d[3])?;
            }
            2 => {
                self.shape(&d, 3)?;
                self.add_storage(units.temporaries[0])?;
                self.capacity(d[1], units.temporaries[1])?;
                self.capacity(d[2], units.temporaries[3])?;
                let mut activation_count = 0;
                let mut previous_activation = None;
                while self.is_meta(Part::TemporaryActivation) {
                    self.pending_states += 1;
                    let t = self.meta(Part::TemporaryActivation)?;
                    require(t[5] <= 2 && (t[4] != ABSENT).then_some(t[4]) == previous_activation)?;
                    activation_count += 1;
                    require(activation_count <= self.lineage)?;
                    if let Some(parent) = previous_activation {
                        require(self.node(key(Kind::Temporary, parent))?.status == 0)?;
                    }
                    previous_activation = Some(t[0]);
                    require(self.function(t[1])?.0 as u64 == t[2])?;
                    let flow = self
                        .contract
                        .executable
                        .function(FunctionId(t[2] as usize))
                        .map_err(|_| Incomplete::InvalidState)?
                        .temporaries
                        .as_ref()
                        .ok_or(Incomplete::InvalidState)?;
                    require((t[3] as usize) < flow.regions.len())?;
                    let index = self.declaration(
                        key(Kind::Temporary, t[0]),
                        t[2],
                        t[3],
                        if t[4] == ABSENT {
                            None
                        } else {
                            Some(key(Kind::Temporary, t[4]))
                        },
                        None,
                        true,
                    )?;
                    let frame = key(Kind::Frame, t[1]);
                    if self.scratch.nodes[index].born {
                        require(self.scratch.nodes[index].edge == Some(frame))?;
                    }
                    self.scratch.nodes[index].born = true;
                    self.scratch.nodes[index].edge = Some(frame);
                    let description = &flow.regions[t[3] as usize];
                    if let Some(parent) = self.scratch.nodes[index].parent {
                        let parent = self.node(parent)?;
                        require(if let Some(expected) = description.parent {
                            parent.edge == Some(frame)
                                && parent.a == t[2]
                                && parent.b == expected.0 as u64
                        } else {
                            parent.edge != Some(frame)
                        })?;
                    } else {
                        require(description.parent.is_none())?;
                    }
                    self.scratch.nodes[index].status = t[5] as u8;
                    self.capacity(t[7], units.temporaries[2])?;
                    let mut count = 0;
                    while self.is_meta(Part::TemporaryOwner) {
                        let o = self.meta(Part::TemporaryOwner)?;
                        self.shape(&o, 4)?;
                        require(o[0] == t[0] && o[3] <= 3)?;
                        let site = flow
                            .sites
                            .get(o[2] as usize)
                            .ok_or(Incomplete::InvalidState)?;
                        require(site.region.0 as u64 == t[3])?;
                        let ty = value_type(site.ty).ok_or(Incomplete::InvalidState)?;
                        let n = self.declaration(
                            Key(Kind::Owner, o[0], o[1]),
                            o[2],
                            0,
                            Some(key(Kind::Temporary, t[0])),
                            Some(ty),
                            true,
                        )?;
                        self.scratch.nodes[n].status = o[3] as u8;
                        match self.take()? {
                            Record::Absent => require(o[3] != 0)?,
                            Record::Payload => {
                                require(o[3] == 0)?;
                                let v = self.held_value(false)?;
                                self.expected(v, ty)?;
                            }
                            _ => return Err(Incomplete::InvalidState),
                        }
                        self.end()?;
                        count += 1;
                    }
                    require(count <= t[7] && t[6] <= count)?;
                    self.optional_value(false)?;
                    self.end()?;
                }
                require(activation_count as u64 <= d[1])?;
                let mut count = 0;
                loop {
                    if let Some(
                        event @ (Record::TemporaryBegin(..)
                        | Record::TemporaryRegister(..)
                        | Record::TemporaryTransfer(..)
                        | Record::TemporaryCleanup(..)
                        | Record::TemporaryRetire(..)),
                    ) = self.peek()
                    {
                        if count < self.scratch.temporaries.len() {
                            require(self.scratch.temporaries[count] == event)?;
                        } else {
                            if self.scratch.temporaries.len() == self.scratch.cap {
                                return Err(Incomplete::Records);
                            }
                            self.scratch.temporaries.push(event);
                        }
                        count += 1;
                    }
                    match self.peek() {
                        Some(Record::TemporaryBegin(id, frame, region, parent)) => {
                            self.take()?;
                            let function = self.function(frame)?;
                            self.declaration(
                                key(Kind::Temporary, id),
                                function.0 as u64,
                                region.0 as u64,
                                parent.map(|p| key(Kind::Temporary, p)),
                                None,
                                false,
                            )?;
                        }
                        Some(Record::TemporaryRegister(id, ordinal, site)) => {
                            self.take()?;
                            let activation = self.node(key(Kind::Temporary, id))?;
                            let flow = self
                                .contract
                                .executable
                                .function(FunctionId(activation.a as usize))
                                .map_err(|_| Incomplete::InvalidState)?
                                .temporaries
                                .as_ref()
                                .ok_or(Incomplete::InvalidState)?;
                            let s = flow.sites.get(site.0).ok_or(Incomplete::InvalidState)?;
                            self.declaration(
                                Key(Kind::Owner, id, ordinal as u64),
                                site.0 as u64,
                                0,
                                Some(key(Kind::Temporary, id)),
                                value_type(s.ty),
                                false,
                            )?;
                        }
                        Some(Record::TemporaryTransfer(id, ordinal, _))
                        | Some(Record::TemporaryCleanup(id, ordinal)) => {
                            self.take()?;
                            self.reference(Key(Kind::Owner, id, ordinal as u64))?;
                        }
                        Some(Record::TemporaryRetire(id)) => {
                            self.take()?;
                            let at = self
                                .scratch
                                .find(key(Kind::Temporary, id), self.work)?
                                .ok_or(Incomplete::InvalidState)?;
                            self.scratch.nodes[at].status = 3;
                        }
                        _ => break,
                    }
                }
                require(count == self.scratch.temporaries.len() && count as u64 <= d[2])?;
            }
            _ => return Err(Incomplete::InvalidState),
        }
        Ok(())
    }
    fn control_address(&mut self, address: replay::Address) -> Valid {
        let control = self.control.ok_or(Incomplete::InvalidState)?;
        self.work.0 = self
            .work
            .0
            .checked_sub(control.site_work() + 1)
            .ok_or(Incomplete::Work)?;
        require(address.occurrence > 0 && control.has_site(address.site))?;
        let (function, _, _, _) = control
            .activation(address.activation)
            .ok_or(Incomplete::InvalidState)?;
        if address.activation == 0 {
            require(function == self.contract.entry())?;
        } else {
            require(
                self.node(key(Kind::Logical, address.activation as u64))?.a == function.0 as u64,
            )?;
        }
        match address.site {
            replay::Site::Capacity(actual, span) => {
                require(actual == function && address.phase == replay::Phase::Reservation)?;
                self.span(span)?;
            }
            replay::Site::Release(actual, span) => {
                require(
                    actual == function
                        && matches!(
                            address.phase,
                            replay::Phase::BeforeAttempt
                                | replay::Phase::ReleaseAttempt
                                | replay::Phase::ReleaseComplete
                                | replay::Phase::ReleaseFailure
                        ),
                )?;
                self.span(span)?;
            }
            replay::Site::Invocation(plan) => {
                let invocation = self
                    .contract
                    .executable
                    .trusted
                    .as_ref()
                    .ok_or(Incomplete::InvalidState)?
                    .invocations
                    .get(plan)
                    .ok_or(Incomplete::InvalidState)?;
                require(invocation.function == function)?;
                require(match address.phase {
                    replay::Phase::BeforeHandoff
                    | replay::Phase::HandoffAccepted
                    | replay::Phase::BeforeAttempt
                    | replay::Phase::Attempt
                    | replay::Phase::Response
                    | replay::Phase::Validation
                    | replay::Phase::Delivery => true,
                    replay::Phase::Protection => invocation.completion.is_some(),
                    _ => false,
                })?;
            }
            replay::Site::Call(..) => return Err(Incomplete::InvalidState),
        }
        Ok(())
    }
    fn recorded_response(&mut self, raw: u64, plan: usize) -> Valid<Option<replay::Response>> {
        let Some(control) = self.control else {
            return Ok(None);
        };
        self.work.0 = self
            .work
            .0
            .checked_sub(control.history_work() + 1)
            .ok_or(Incomplete::Work)?;
        let birth = control.birth_for_raw(raw).ok_or(Incomplete::InvalidState)?;
        require(birth.plan == plan)?;
        let address = replay::Address {
            site: replay::Site::Invocation(plan),
            activation: birth.activation,
            occurrence: birth.occurrence,
            phase: replay::Phase::Response,
        };
        for record in &self.scratch.controls {
            self.work.spend()?;
            if let Record::ControlledResponse(actual, response) = record {
                if *actual == address {
                    return Ok(Some(*response));
                }
            }
        }
        Err(Incomplete::InvalidState)
    }
    fn response_value(
        &mut self,
        raw: u64,
        plan: usize,
        tag: u64,
        ty: hir::RangeTypeId,
        value: i64,
    ) -> Valid {
        if let Some(response) = self.recorded_response(raw, plan)? {
            require(match response {
                replay::Response::Value(expected, number, _) => {
                    tag == 0 && expected == ty && number == value
                }
                replay::Response::Error(expected, number, _) => {
                    tag == 1 && expected == ty && number == value
                }
                _ => false,
            })?;
        }
        Ok(())
    }
    fn control_history(&mut self, record: Record) -> Valid {
        if self.scratch.controls.len() == self.scratch.cap {
            return Err(Incomplete::Records);
        }
        for previous in &self.scratch.controls {
            self.work.spend()?;
            let duplicate = match (*previous, record) {
                (Record::Control(a, 1), Record::Control(b, 1)) => a == b,
                (Record::Control(a, 0), Record::Control(b, 0)) => a == b,
                (Record::ControlledResponse(a, _), Record::ControlledResponse(b, _)) => a == b,
                (Record::Releasing(a, _, _), Record::Releasing(b, _, _)) => a == b,
                _ => false,
            };
            require(!duplicate)?;
        }
        self.scratch.controls.push(record);
        Ok(())
    }
    fn finish_controls(&mut self) -> Valid {
        let Some(control) = self.control else {
            return Ok(());
        };
        self.work.0 = self
            .work
            .0
            .checked_sub(control.input_work())
            .ok_or(Incomplete::Work)?;
        require(
            self.logical_count == control.activation_count()
                && self.model_host == control.stopped(),
        )?;
        let mut consumed = 0;
        for index in 0..self.scratch.controls.len() {
            self.work.spend()?;
            let record = self.scratch.controls[index];
            if matches!(record, Record::Control(_, 1)) {
                consumed += 1;
            }
            if let Record::ControlledResponse(address, response) = record {
                match address.site {
                    replay::Site::Invocation(plan) => {
                        self.work.0 = self
                            .work
                            .0
                            .checked_sub(control.history_work() + 1)
                            .ok_or(Incomplete::Work)?;
                        let raw = control
                            .raw_for_birth(replay::Birth {
                                plan,
                                activation: address.activation,
                                occurrence: address.occurrence,
                            })
                            .ok_or(Incomplete::InvalidState)?;
                        let invocation = self.node(key(Kind::Invocation, raw))?;
                        let (tag, prefix) = match response {
                            replay::Response::Open(_) => (0, 0),
                            replay::Response::Value(_, _, prefix) => (0, prefix),
                            replay::Response::Error(_, _, prefix) => (1, prefix),
                            _ => return Err(Incomplete::InvalidState),
                        };
                        require(
                            invocation.status >= 2
                                && invocation.tag == tag
                                && invocation.statement == prefix as usize,
                        )?;
                    }
                    replay::Site::Release(..) => {
                        let replay::Response::Release(birth, success) = response else {
                            return Err(Incomplete::InvalidState);
                        };
                        let mut binding = address;
                        binding.phase = replay::Phase::BeforeAttempt;
                        let mut sensor = None;
                        for other in &self.scratch.controls {
                            self.work.spend()?;
                            if let Record::Releasing(actual, 1, raw) = other {
                                if *actual == binding {
                                    sensor = Some(*raw);
                                }
                            }
                        }
                        let sensor = sensor.ok_or(Incomplete::InvalidState)?;
                        let state = self.node(key(Kind::Sensor, sensor))?;
                        require(state.statement == if success { 2 } else { 3 })?;
                        self.work.0 = self
                            .work
                            .0
                            .checked_sub(control.history_work() + 1)
                            .ok_or(Incomplete::Work)?;
                        let invocation = control
                            .raw_for_birth(birth)
                            .ok_or(Incomplete::InvalidState)?;
                        let mut associated = false;
                        for production in &self.scratch.nodes {
                            self.work.spend()?;
                            if production.key.0 == Kind::Production
                                && production.edge == Some(key(Kind::Sensor, sensor))
                                && production.parent == Some(key(Kind::Invocation, invocation))
                                && production.a == birth.plan as u64
                            {
                                associated = true;
                            }
                        }
                        require(associated)?;
                    }
                    _ => return Err(Incomplete::InvalidState),
                }
                let mut reached = false;
                for other in &self.scratch.controls {
                    self.work.spend()?;
                    if *other == Record::Control(address, 0) {
                        reached = true;
                    }
                }
                require(reached)?;
            }
        }
        require(consumed == control.used_responses())?;
        for index in 0..self.scratch.nodes.len() {
            self.work.spend()?;
            let node = self.scratch.nodes[index];
            if node.key.0 == Kind::Invocation && node.status >= 2 {
                self.recorded_response(node.key.1, node.b as usize)?;
            }
        }
        Ok(())
    }
    fn finish_graph(&mut self) -> Valid {
        self.stored_references()?;
        if let Some(root) = self.transit {
            let node = self.node(key(Kind::Result, root))?;
            require(node.status == 1 && node.edge.is_none())?;
            if let Some(expected) = self.transit_type {
                require(node.ty == Some(expected))?;
            }
        }
        for index in 0..self.scratch.links.len() {
            self.work.spend()?;
            let link = self.scratch.links[index];
            let k = match link {
                Link::Reference(k) | Link::Expected(k, _) | Link::Owner(k, _) => k,
                Link::Borrow(frame, place, kind) => {
                    let target = self.node(frame)?;
                    require(target.declared == self.stamp && target.status == 0)?;
                    let mut available = false;
                    for slot in &self.scratch.slots {
                        self.work.spend()?;
                        if slot.frame == frame.1 && slot.place == place && slot.state == 1 {
                            available = true;
                        }
                    }
                    protection(Protection::Access, available)?;
                    for prior in &self.scratch.links[..index] {
                        self.work.spend()?;
                        if let Link::Borrow(other, location, access) = prior {
                            if *other == frame && *location == place {
                                require(
                                    kind == BorrowKind::Shared && *access == BorrowKind::Shared,
                                )?;
                            }
                        }
                    }
                    continue;
                }
                Link::Generation(frame, local, id) => {
                    let generation = self.node(key(Kind::Generation, id))?;
                    require(generation.a == local.0 as u64)?;
                    let scope = self.node(generation.parent.ok_or(Incomplete::InvalidState)?)?;
                    require(scope.parent == Some(key(Kind::Frame, frame)))?;
                    for slot in &self.scratch.slots {
                        self.work.spend()?;
                        if slot.frame == frame
                            && slot.place == Place::Local(local)
                            && slot.state == 1
                        {
                            require(
                                generation.status == 0
                                    && generation.declared == self.stamp
                                    && scope.declared == self.stamp,
                            )?;
                        }
                    }
                    continue;
                }
                Link::PayloadParent(child, parent) => {
                    let node = self.node(child)?;
                    require(node.edge == Some(parent))?;
                    continue;
                }
                Link::ProductionCell(cell, production) => {
                    let cell = self.node(cell)?;
                    let row = self.node(production)?;
                    let approved = self
                        .contract
                        .executable
                        .trusted
                        .as_ref()
                        .ok_or(Incomplete::InvalidState)?;
                    let plan = approved
                        .invocations
                        .get(row.a as usize)
                        .ok_or(Incomplete::InvalidState)?;
                    let invocation = self.node(row.parent.ok_or(Incomplete::InvalidState)?)?;
                    require(invocation.status >= 2 && invocation.tag == row.status)?;
                    require(
                        row.b == cell.key.1
                            && row.born
                            && row.status == cell.tag
                            && cell.ty == Some(ValueType::Result(plan.result))
                            && cell.b == plan.function.0 as u64
                            && cell.origin == Some(plan.source),
                    )?;
                    continue;
                }
                Link::Completion(cell, invocation, plan) => {
                    let cell = self.node(cell)?;
                    require(cell.status == 3 && cell.statement == 2)?;
                    let production = self.node(key(Kind::Production, cell.block as u64))?;
                    require(production.parent == Some(invocation) && production.a == plan as u64)?;
                    continue;
                }
            };
            let node = self.node(k)?;
            if matches!(k.0, Kind::Staging | Kind::Pending | Kind::Replacement) {
                require(node.declared == self.stamp)?;
            }
            match link {
                Link::Expected(_, ty) => require(node.ty == Some(ty))?,
                Link::Owner(_, role) => {
                    for prior in &self.scratch.links[..index] {
                        self.work.spend()?;
                        if let Link::Owner(other, _) = prior {
                            require(*other != k)?;
                        }
                    }
                    match k.0 {
                        Kind::Result => require(match role {
                            0 => node.status == 1,
                            1 => matches!(node.status, 1 | 4),
                            2 => node.status == 2,
                            3 => node.status == 3,
                            _ => false,
                        })?,
                        Kind::Owner => {
                            require(role == 0 && node.status == 0)?;
                            let activation =
                                self.node(node.parent.ok_or(Incomplete::InvalidState)?)?;
                            require(activation.status < 2)?;
                        }
                        Kind::Sensor => require(node.status == 1)?,
                        Kind::Leaf => require(node.status != 2)?,
                        _ => return Err(Incomplete::InvalidState),
                    }
                }
                _ => (),
            }
        }
        for index in 0..self.scratch.nodes.len() {
            self.work.spend()?;
            let node = self.scratch.nodes[index];
            if node.key.0 == Kind::Logical {
                let frame = self.node(node.edge.ok_or(Incomplete::InvalidState)?)?;
                require(frame.a == node.a && frame.origin == node.origin)?;
                let parent = if let Some(parent) = node.parent {
                    self.node(parent)?.edge
                } else {
                    None
                };
                require(frame.parent == parent)?;
            }
            if node.key.0 == Kind::Frame && node.declared != self.stamp {
                self.scratch.nodes[index].status = 1;
            }
            if node.key.0 == Kind::Result && node.born {
                let mut owners = 0;
                let mut parents = 0;
                for link in &self.scratch.links {
                    self.work.spend()?;
                    match link {
                        Link::Owner(k, role)
                            if *k == node.key && !(node.status == 4 && *role == 1) =>
                        {
                            owners += 1
                        }
                        Link::PayloadParent(k, _) if *k == node.key => parents += 1,
                        _ => (),
                    }
                }
                require(parents == usize::from(node.edge.is_some()))?;
                if node.status == 1
                    && (self.publication == Some(node.key.1) || self.transit == Some(node.key.1))
                {
                    require(owners <= 1)?;
                } else {
                    require(owners == usize::from(matches!(node.status, 1..=3)))?;
                }
                let mut edge = node.edge;
                let mut depth = 0;
                while let Some(parent) = edge {
                    self.work.spend()?;
                    depth += 1;
                    require(depth <= 32)?;
                    edge = self.node(parent)?.edge;
                }
            }
            if matches!(node.key.0, Kind::Sensor | Kind::Leaf) {
                let mut owners = 0;
                for link in &self.scratch.links {
                    self.work.spend()?;
                    if let Link::Owner(k, _) = link {
                        if *k == node.key {
                            owners += 1;
                        }
                    }
                }
                if node.key.0 == Kind::Sensor {
                    require(owners == usize::from(node.status == 1))?;
                } else if node.born {
                    if self.cleanup_leaf == Some(node.key.1) {
                        require(node.status != 2 && owners <= 1)?;
                    } else {
                        require(owners == usize::from(node.status != 2))?;
                    }
                }
            }
        }
        Ok(())
    }
    fn snapshot(&mut self) -> Valid<Cut> {
        let Record::Cut(cut, fuel, depth, origin, expression, terminal) = self.take()? else {
            return Err(Incomplete::InvalidState);
        };
        require(
            fuel >= self.last_fuel && fuel <= self.limits.steps && depth <= self.limits.call_depth,
        )?;
        if self.model_host.is_some() {
            require(matches!(cut, Cut::Transition | Cut::Final))?;
        }
        self.last_fuel = fuel;
        require(!self.last_terminal || terminal)?;
        self.last_depth = depth;
        self.last_terminal = terminal;
        self.span(origin)?;
        if let Some(s) = expression {
            self.span(s)?;
        }
        let Record::OriginKind(kind) = self.take()? else {
            return Err(Incomplete::InvalidState);
        };
        self.origin_pair(Origin { span: origin, kind })?;
        let Record::Inventory(stamp, slots, operands, tasks, mask) = self.take()? else {
            return Err(Incomplete::InvalidState);
        };
        require(stamp == self.snapshots && mask <= 15)?;
        require(mask & self.mask == self.mask)?;
        self.mask = mask;
        self.stamp = stamp;
        self.snapshots += 1;
        self.scratch.links.clear();
        self.scratch.slots.clear();
        self.storage = 0;
        self.held = 0;
        self.pending_states = 0;
        for node in &mut self.scratch.nodes {
            self.work.spend()?;
            if node.key.0 == Kind::Sensor {
                node.status = 0;
            }
        }
        let mut parent = None;
        let mut frame_count = 0;
        let mut slot_count = 0;
        while let Some(Record::Frame(id, function, block, statement, actual_parent, call_site)) =
            self.peek()
        {
            self.take()?;
            require(parent == actual_parent)?;
            self.span(call_site)?;
            let mut permitted = false;
            for f in self.contract.functions() {
                self.work.spend()?;
                if *f == function {
                    permitted = true;
                    break;
                }
            }
            require(permitted)?;
            let definition = self
                .contract
                .executable
                .function(function)
                .map_err(|_| Incomplete::InvalidState)?;
            let mut found = false;
            for (bid, body) in definition.blocks() {
                self.work.spend()?;
                if bid == block {
                    found = statement <= body.statements().len();
                    break;
                }
            }
            require(found)?;
            if self
                .scratch
                .find(key(Kind::Frame, id), self.work)?
                .is_none()
            {
                if let Some(parent) = parent {
                    require(
                        self.action_frame == Some(parent)
                            && self.action_callee == Some(function)
                            && self.action_callsite == Some(call_site),
                    )?;
                } else {
                    require(
                        function == self.contract.entry()
                            && call_site
                                == self.contract.executable.program.function(function).span(),
                    )?;
                }
            }
            let index = self.declaration(
                key(Kind::Frame, id),
                function.0 as u64,
                0,
                parent.map(|p| key(Kind::Frame, p)),
                None,
                true,
            )?;
            if let Some(previous) = self.scratch.nodes[index].origin {
                require(previous == call_site)?;
            }
            self.control_cursor(index, block, statement, definition.entry())?;
            self.scratch.nodes[index].origin = Some(call_site);
            self.scratch.nodes[index].block = block.0;
            self.scratch.nodes[index].statement = statement;
            parent = Some(id);
            frame_count += 1;
            let Record::FrameStorage(capacity) = self.take()? else {
                return Err(Incomplete::InvalidState);
            };
            self.capacity(capacity as u64, self.contract.schedule().machine[3])?;
            let mut local_count = 0;
            while let Some(Record::Slot(place, state)) = self.peek() {
                self.take()?;
                require(state <= 5)?;
                let ty = self.place(id, place)?;
                for prior in &self.scratch.slots {
                    self.work.spend()?;
                    require(prior.frame != id || prior.place != place)?;
                }
                if self.scratch.slots.len() == self.scratch.cap {
                    return Err(Incomplete::Records);
                }
                self.scratch.slots.push(SlotRow {
                    frame: id,
                    place,
                    state,
                    reference: None,
                    reference_root: None,
                });
                if state == 1 {
                    let value = self.stored_value()?;
                    if let Some(reference) = value.reference {
                        let (expected, root) = self.reference_origin(id, place)?;
                        require(reference == expected)?;
                        let root = self.reference_binding(id, place, reference, root)?;
                        let slot = self
                            .scratch
                            .slots
                            .last_mut()
                            .ok_or(Incomplete::InvalidState)?;
                        slot.reference = Some(reference);
                        slot.reference_root = Some(root);
                    }
                    self.expected(value, ty)?;
                }
                if matches!(ty, ValueType::SharedRef(_) | ValueType::MutableRef(_)) {
                    self.reference_history(id, place, state)?;
                }
                local_count += 1;
                slot_count += 1;
            }
            require(local_count <= capacity)?;
            self.end()?;
        }
        require(frame_count == depth && slot_count == slots)?;
        self.top_bool = None;
        self.top_result = None;
        for _ in 0..operands {
            require(self.take()? == Record::Operand)?;
            self.top_bool = match self.peek() {
                Some(Record::Bool(value)) => Some(value),
                _ => None,
            };
            self.top_result = self
                .held_value(false)?
                .handle
                .filter(|k| k.0 == Kind::Result)
                .map(|k| k.1);
        }
        let queue_start = self.at;
        let (mut previous, previous_end) = self.queue.unwrap_or((0, 0));
        self.pending_task = None;
        for _ in 0..tasks {
            let start = self.at;
            self.task(false)?;
            if previous < previous_end {
                let end = previous
                    .checked_add(self.at - start)
                    .ok_or(Incomplete::InvalidState)?;
                protection(Protection::Queue, end <= previous_end)?;
                self.same_task_records((previous, end), (start, self.at))?;
                previous = end;
            } else {
                self.bind_queued_task(start, self.at)?;
            }
            self.pending_task = Some((start, self.at));
        }
        protection(Protection::Queue, previous == previous_end)?;
        self.queue = Some((queue_start, self.at));
        for which in 0..3 {
            if mask & (1 << which) != 0 {
                self.state(which)?;
            }
        }
        require((mask & 8 != 0) == self.contract.executable.trusted.is_some())?;
        if mask & 8 != 0 {
            self.trusted_state()?;
        }
        let Record::Accounting(limits, storage) = self.take()? else {
            return Err(Incomplete::InvalidState);
        };
        require(limits == self.limits)?;
        let b = self.meta(Part::Buffers)?;
        self.shape(&b, 6)?;
        self.capacity(b[0], self.contract.schedule().machine[0])?;
        self.capacity(b[1], self.contract.schedule().machine[1])?;
        self.capacity(b[2], self.contract.schedule().machine[2])?;
        require(depth as u64 <= b[0] && tasks as u64 <= b[1] && operands as u64 <= b[2])?;
        if b[3] != ABSENT {
            self.reference(key(Kind::Frame, b[3]))?;
        }
        if b[4] != ABSENT {
            self.reference(key(Kind::Temporary, b[4]))?;
        }
        require(storage == Some(self.storage))?;
        self.end()?;
        self.finish_graph()?;
        Ok(cut)
    }
}

fn value_type(ty: ExprType) -> Option<ValueType> {
    Some(match ty {
        ExprType::Result(t) => ValueType::Result(t),
        ExprType::Bool => ValueType::Bool,
        ExprType::Range(t) => ValueType::Range(t),
        ExprType::Record(t) => ValueType::Record(t),
        ExprType::Resource(t) => ValueType::Resource(t),
        ExprType::SharedRef(t) => ValueType::SharedRef(t),
        ExprType::MutableRef(t) => ValueType::MutableRef(t),
        ExprType::IntegerLiteral => return None,
    })
}

fn validate<'a>(
    contract: &'a contract::Contract<'a>,
    capture: &Capture,
    scratch: &mut Scratch,
    work: &mut Work,
    limits: ExecutionLimits,
    outcome: Option<Result<&ExecutionResult, &ExecutionError>>,
    control: Option<&replay::Controller>,
) -> Valid {
    validate_records(
        contract,
        capture,
        &capture.records,
        scratch,
        work,
        limits,
        outcome,
        control,
    )
}

// N1 can validate the predecessor's actual capture vocabulary separately
// from explicitly tagged additional observations. The caller must validate
// all removed N1 rows independently before it can seal an N1 view.
#[allow(clippy::too_many_arguments)]
fn validate_records<'a>(
    contract: &'a contract::Contract<'a>,
    capture: &Capture,
    records: &[Record],
    scratch: &mut Scratch,
    work: &mut Work,
    limits: ExecutionLimits,
    outcome: Option<Result<&ExecutionResult, &ExecutionError>>,
    control: Option<&replay::Controller>,
) -> Valid {
    scratch.clear();
    let mut v = Validator {
        contract,
        records,
        at: 0,
        scratch,
        work,
        stamp: 0,
        realm: None,
        last_fuel: 0,
        snapshots: 0,
        trusted_count: 0,
        leaf_count: 0,
        lineage: capture.limits.lineage,
        mask: 0,
        storage: 0,
        limits,
        delivered: false,
        action_frame: None,
        action_plan: None,
        action_callee: None,
        action_callsite: None,
        leaf_birth: None,
        cleanup_leaf: None,
        publication: None,
        delivered_root: None,
        transit: None,
        transit_type: None,
        last_depth: 0,
        last_terminal: false,
        held: 0,
        pending_states: 0,
        control,
        logical_count: 0,
        model_host: None,
        last_reached: None,
        pending_task: None,
        queue: None,
        producer: None,
        top_bool: None,
        top_result: None,
    };
    let result = (|| {
        require(capture.controlled == control.is_some())?;
        if let Some(control) = control {
            require(control.bound(contract.executable, contract.entry(), limits))?;
            if control.rejected() {
                return Err(Incomplete::Admission);
            }
        }
        require(v.snapshot()? == Cut::Start)?;
        let mut last = Cut::Start;
        loop {
            if last == Cut::Final {
                break;
            }
            match v.peek() {
                Some(Record::Cut(..)) => last = v.snapshot()?,
                Some(Record::LogicalActivation(
                    id,
                    raw,
                    function,
                    parent,
                    call_site,
                    occurrence,
                )) => {
                    v.take()?;
                    require(v.model_host.is_none() && id == v.logical_count)?;
                    let control = v.control.ok_or(Incomplete::InvalidState)?;
                    require(
                        control.activation(id) == Some((function, parent, call_site, occurrence)),
                    )?;
                    if id == 0 {
                        require(
                            function == contract.entry() && parent.is_none() && occurrence == 0,
                        )?;
                    } else {
                        require(parent.is_some_and(|parent| parent < id) && occurrence > 0)?;
                    }
                    let index = v.declaration(
                        key(Kind::Logical, id as u64),
                        function.0 as u64,
                        occurrence,
                        parent.map(|id| key(Kind::Logical, id as u64)),
                        None,
                        true,
                    )?;
                    v.scratch.nodes[index].edge = Some(key(Kind::Frame, raw));
                    v.scratch.nodes[index].origin = Some(call_site);
                    v.logical_count += 1;
                }
                Some(Record::Releasing(address, kind, raw)) => {
                    v.take()?;
                    require(
                        v.model_host.is_none()
                            && kind <= 1
                            && address.phase == replay::Phase::BeforeAttempt,
                    )?;
                    v.control_address(address)?;
                    let resource = key(if kind == 0 { Kind::Leaf } else { Kind::Sensor }, raw);
                    let node = v.node(resource)?;
                    require(if kind == 0 {
                        node.born && node.status != 2
                    } else {
                        node.status == 1
                    })?;
                    let mut held = false;
                    for link in &v.scratch.links {
                        v.work.spend()?;
                        if matches!(link,Link::Owner(k,_) if *k==resource) {
                            held = true;
                        }
                    }
                    require(held)?;
                    v.control_history(Record::Releasing(address, kind, raw))?;
                }
                Some(Record::ControlledResponse(address, response)) => {
                    v.take()?;
                    require(v.model_host.is_none())?;
                    v.control_address(address)?;
                    let control = v.control.ok_or(Incomplete::InvalidState)?;
                    v.work.0 = v
                        .work
                        .0
                        .checked_sub(control.site_work() + 1)
                        .ok_or(Incomplete::Work)?;
                    control
                        .response_valid(contract, replay::Item { address, response })
                        .map_err(|_| Incomplete::InvalidState)?;
                    v.control_history(Record::ControlledResponse(address, response))?;
                }
                Some(Record::Control(address, status)) => {
                    v.take()?;
                    v.control_address(address)?;
                    require(status <= 2)?;
                    let control = v.control.ok_or(Incomplete::InvalidState)?;
                    if v.model_host.is_some() {
                        let mut failure = v.model_host.unwrap();
                        failure.phase = replay::Phase::ReleaseFailure;
                        require(status == 0 && address == failure)?;
                    }
                    if status == 0 {
                        if address.phase == replay::Phase::Reservation {
                            let Cut::Storage(bytes) = last else {
                                return Err(Incomplete::InvalidState);
                            };
                            require(
                                bytes > 0
                                    && v.storage
                                        .checked_add(bytes)
                                        .is_some_and(|n| n <= limits.working_storage),
                            )?;
                        }
                        if address.phase == replay::Phase::BeforeHandoff {
                            let replay::Site::Invocation(plan) = address.site else {
                                return Err(Incomplete::InvalidState);
                            };
                            require(v.action_plan == Some(plan))?;
                        }
                        v.last_reached = Some(address);
                        v.control_history(Record::Control(address, 0))?;
                    } else if status == 1 {
                        v.work.0 = v
                            .work
                            .0
                            .checked_sub(control.input_work())
                            .ok_or(Incomplete::Work)?;
                        require(control.consumed(address))?;
                        v.control_history(Record::Control(address, 1))?;
                    } else {
                        v.work.0 = v
                            .work
                            .0
                            .checked_sub(control.input_work())
                            .ok_or(Incomplete::Work)?;
                        require(v.last_reached == Some(address) && control.modeled(address))?;
                        v.model_host = Some(address);
                    }
                }
                Some(Record::Executing) => {
                    require(v.model_host.is_none())?;
                    v.transition_complete()?;
                    v.take()?;
                    let Some(Record::Continuation(frame)) = v.peek() else {
                        return Err(Incomplete::InvalidState);
                    };
                    v.action_frame = Some(frame);
                    let expected = v.pending_task.take();
                    let start = v.at;
                    v.task(true)?;
                    if let Some(expected) = expected {
                        v.same_task_records(expected, (start, v.at))?;
                        let (from, _) = v.queue.ok_or(Incomplete::InvalidState)?;
                        v.queue = Some((from, expected.0));
                    } else {
                        // The initial Drive can be pushed and popped between
                        // the last admission snapshot and its first action.
                        let node = v.node(key(Kind::Frame, frame))?;
                        protection(
                            Protection::Queue,
                            v.producer.is_none()
                                && v.records.get(start + 1).is_some_and(
                                    |r| matches!(r, Record::Meta(Part::Task, d) if d[0] == 0),
                                )
                                && node.a == contract.entry().0 as u64
                                && node.block == 0
                                && node.statement == 0,
                        )?;
                    }
                    v.transition_producer(start, v.at)?;
                    v.finish_graph()?;
                }
                Some(Record::Publication(id, delivered)) => {
                    v.take()?;
                    let root = id as u64;
                    if delivered {
                        require(v.publication == Some(root))?;
                        v.publication = None;
                        v.delivered_root = Some(root);
                    } else {
                        require(
                            v.publication.is_none()
                                && v.delivered_root.is_none()
                                && v.last_depth == 0,
                        )?;
                        let node = v.node(key(Kind::Result, root))?;
                        let declared = contract
                            .executable
                            .program
                            .function(contract.entry())
                            .as_ordinary()
                            .ok_or(Incomplete::InvalidState)?
                            .return_type;
                        require(node.status == 1 && node.edge.is_none() && node.ty == declared)?;
                        v.publication = Some(root);
                    }
                }
                Some(Record::CleanupLeaf(id, finished)) => {
                    v.take()?;
                    if finished {
                        require(v.cleanup_leaf == Some(id))?;
                        v.cleanup_leaf = None;
                    } else {
                        require(v.cleanup_leaf.is_none())?;
                        let node = v.node(key(Kind::Leaf, id))?;
                        require(node.born && node.status != 2)?;
                        v.cleanup_leaf = Some(id);
                    }
                }
                Some(Record::Transit(id, finished)) => {
                    v.take()?;
                    let root = id as u64;
                    if finished {
                        require(v.transit == Some(root))?;
                        v.finish_graph()?;
                        v.transit = None;
                        v.transit_type = None;
                    } else {
                        require(v.transit.is_none())?;
                        match v.take()? {
                            Record::Operand => v.transit_type = None,
                            Record::Destination(frame, place, None) => {
                                v.transit_type = Some(v.place(frame, place)?)
                            }
                            _ => return Err(Incomplete::InvalidState),
                        }
                        v.transit = Some(root);
                    }
                }
                _ => break,
            }
        }
        require(last == Cut::Final && v.snapshots == capture.snapshots)?;
        v.delivered = true;
        match v.take()? {
            Record::Delivered => {
                require(
                    v.last_depth == 0
                        && !v.last_terminal
                        && v.held == 0
                        && v.pending_states == 0
                        && v.publication.is_none()
                        && v.transit.is_none()
                        && v.cleanup_leaf.is_none(),
                )?;
                for node in &v.scratch.nodes {
                    v.work.spend()?;
                    if node.key.0 == Kind::Result && node.born {
                        require(node.status >= 4)?;
                    }
                    if node.key.0 == Kind::Temporary {
                        require(node.status == 3)?;
                    }
                }
                let actual = outcome
                    .ok_or(Incomplete::Pending)?
                    .map_err(|_| Incomplete::InvalidState)?;
                let start = v.at;
                let definition = contract
                    .executable
                    .program
                    .function(contract.entry())
                    .as_ordinary()
                    .ok_or(Incomplete::InvalidState)?;
                if let Some(ValueType::Result(ty)) = definition.return_type {
                    let root = v.delivered_root.ok_or(Incomplete::InvalidState)?;
                    let node = v.node(key(Kind::Result, root))?;
                    require(node.status == 5 && node.ty == Some(ValueType::Result(ty)))?;
                } else {
                    require(v.delivered_root.is_none())?;
                }
                match definition.return_type {
                    Some(ty) => {
                        let value = v.value(0, false)?;
                        v.expected(value, ty)?;
                    }
                    None => require(v.take()? == Record::NoValue)?,
                }
                let end = v.at;
                v.at = start;
                match actual {
                    ExecutionResult::NoValue => require(v.take()? == Record::NoValue)?,
                    ExecutionResult::Value(value) => v.public_value(value)?,
                }
                require(v.at == end)?;
            }
            Record::Stop(class, origin, expression) => {
                require(v.delivered_root.is_none())?;
                require((1..=4).contains(&class))?;
                v.span(origin)?;
                if let Some(s) = expression {
                    v.span(s)?;
                }
                let actual = outcome
                    .ok_or(Incomplete::Pending)?
                    .err()
                    .ok_or(Incomplete::InvalidState)?;
                require(origin == actual.origin && expression == actual.expression)?;
                let actual_class = match actual.kind {
                    ErrorKind::RangeTrap { .. } => 1,
                    ErrorKind::ConfiguredLimit(_) => 2,
                    ErrorKind::Integrity(_) => 3,
                    ErrorKind::Host(_) => 4,
                    _ => 0,
                };
                require(class == actual_class)?;
                if class == 4 {
                    let modeled = v
                        .model_host
                        .is_some_and(|address| control.is_some_and(|c| c.modeled(address)));
                    if !modeled || actual.kind != ErrorKind::Host("modeled abstract Host") {
                        return Err(Incomplete::UnmatchedPhysicalFailure);
                    }
                } else {
                    require(v.model_host.is_none())?;
                }
                if class == 1 {
                    let Record::Trap(ty, min, max, computed) = v.take()? else {
                        return Err(Incomplete::InvalidState);
                    };
                    let r = contract
                        .executable
                        .program
                        .ranges()
                        .get(ty.0)
                        .ok_or(Incomplete::InvalidState)?;
                    require(
                        r.min == min
                            && r.max == max
                            && (computed < i128::from(min) || computed > i128::from(max)),
                    )?;
                    require(
                        actual.kind
                            == ErrorKind::RangeTrap {
                                ty,
                                min,
                                max,
                                computed,
                            },
                    )?;
                } else if class == 2 {
                    let Record::Limit(name) = v.take()? else {
                        return Err(Incomplete::InvalidState);
                    };
                    require(!name.is_empty() && name.len() <= 128)?;
                    require(actual.kind == ErrorKind::ConfiguredLimit(name))?;
                }
            }
            _ => return Err(Incomplete::InvalidState),
        }
        v.end()?;
        v.finish_controls()?;
        require(v.at == v.records.len())
    })();
    #[cfg(test)]
    if let Err(reason) = result {
        eprintln!(
            "K35 independent validation at record {}: {:?}",
            v.at, reason
        );
    }
    result
}

fn task_keys(d: [u64; 8]) -> impl Iterator<Item = Key> {
    let mut keys = [None; 2];
    keys[0] = match d[0] {
        2 | 5 => Some(key(Kind::Temporary, d[2])),
        3 | 4 => Some(key(Kind::Temporary, d[1])),
        12 => Some(key(Kind::Replacement, d[1])),
        16 | 17 => Some(key(Kind::Pending, d[1])),
        18 | 19 => Some(key(Kind::Staging, d[1])),
        20 => Some(key(Kind::Result, d[1])),
        22 => Some(key(Kind::Temporary, d[3])),
        _ => None,
    };
    keys.into_iter().flatten()
}

// M5 validation and correspondence are kept separate from capture. No capture
// success flag is accepted as a substitute for parsing and validating evidence.
pub fn compare(a: &Session<'_>, b: &Session<'_>, limits: ComparisonLimits) -> Comparison {
    match compare_inner(a, b, limits) {
        Ok(result) => result,
        Err(reason) => Comparison::Inconclusive(reason),
    }
}

// A local validation token borrows the actual capture for its whole lifetime.
// It is intentionally not an N1 execution view: the N1-specific projection and
// association must still be validated before semantic comparison is possible.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::execution) struct LocallyValidatedSession<'s, 'e> {
    pub(super) session: &'s Session<'e>,
    pub(super) capture: Ref<'s, Capture>,
    /// Positions in the original borrowed capture, never indices into a
    /// filtered scratch stream. N1 semantic projection must validate them.
    #[cfg(test)]
    pub(super) n1_indices: Vec<usize>,
    /// Capture indices only: values remain borrowed from the original
    /// invocation. These are not N1 slot generations or a view seal.
    #[cfg(test)]
    pub(super) n1_constructor_witnesses: Vec<N1ConstructorWitnessIndex>,
    #[cfg(test)]
    pub(super) n1_validation_work: usize,
    #[cfg(test)]
    pub(super) n1_retained_storage: usize,
}

#[cfg_attr(not(test), allow(dead_code))]
fn validate_one(
    session: &Session<'_>,
    capture: &Capture,
    scratch: &mut Scratch,
    work: &mut Work,
    limits: ComparisonLimits,
    control: Option<&replay::Controller>,
) -> Valid {
    if let Some(reason) = capture.incomplete {
        return Err(reason);
    }
    if !capture.finished {
        return Err(Incomplete::Pending);
    }
    protection(
        Protection::Seal,
        capture.sealed_count == Some(capture.records.len()),
    )?;
    if capture.records.len() > limits.records {
        return Err(Incomplete::Records);
    }
    validate(
        session.contract,
        capture,
        scratch,
        work,
        session.machine().limits,
        session.primary(),
        control,
    )
}

#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(super) struct N1ConstructorWitnessIndex {
    pub(super) action: usize,
    pub(super) cut: usize,
    pub(super) operand: usize,
    pub(super) removal: usize,
    pub(super) builder: usize,
    pub(super) ordinal: usize,
    pub(super) pending: Option<usize>,
}

#[cfg(test)]
struct N1PredecessorProjection {
    predecessor: Vec<Record>,
    // Every removed row remains identified by its original capture index.
    indices: Vec<usize>,
    constructor_witnesses: Vec<N1ConstructorWitnessIndex>,
}

#[cfg(test)]
fn n1_value_matches_operand(words: [u64; 8], records: &[Record], operand: usize) -> bool {
    let at = |delta: usize| {
        operand
            .checked_add(delta)
            .and_then(|i| records.get(i))
            .copied()
    };
    if at(0) != Some(Record::Operand) {
        return false;
    }
    match words[2] {
        1 => matches!(at(1), Some(Record::Bool(value)) if u64::from(value) == words[4]),
        2 => {
            matches!(at(1), Some(Record::Range(ty, value)) if ty.0 as u64 == words[3] && value as u64 == words[4])
        }
        3 => matches!(at(1), Some(Record::Raw(value)) if value as u64 == words[4]),
        4 => matches!((at(1),at(2),at(3),at(4),at(5),at(6)), (
            Some(Record::Meta(Part::Record, record)),
            Some(Record::Meta(Part::Field, x)), Some(Record::Range(x_ty, x_value)),
            Some(Record::Meta(Part::Field, left)), Some(Record::Range(left_ty, left_value)), Some(Record::End))
            if record[0] == words[3] && x[0] == 0 && left[0] == 1
                && x_ty.0 == 0 && left_ty.0 == 1
                && x_value as u64 == words[4] && left_value as u64 == words[5]),
        _ => false,
    }
}

/// Validate only the framing and canonical scalar images of one private
/// observed transition. Complete producer, slot-generation, queue and
/// terminal proofs remain the responsibility of the N1 local replay.
#[cfg(test)]
fn n1_slot_image_shape(words: [u64; 8], state: u64, contract: &contract::Contract<'_>) -> bool {
    if words[0] != 1 || words[6] != 0 || words[7] != 0 {
        return false;
    }
    let ranges = contract.executable.program.ranges();
    let in_range = |id: usize, bits: u64| {
        ranges.get(id).is_some_and(|range| {
            range.id.0 == id && (bits as i64) >= range.min && (bits as i64) <= range.max
        })
    };
    if state != 1 {
        return matches!(state, 0 | 2 | 3 | 4 | 5 | 255)
            && words[1..6] == [0, u32::MAX as u64, 0, 0, 0];
    }
    match words[1] {
        1 => words[2] == 0xffff_fffe && words[3] == 0 && words[4] <= 1 && words[5] == 0,
        2 => {
            words[3] == 0
                && words[5] == 0
                && (words[2] == 0xffff_fffd
                    || (words[2] <= 2 && in_range(words[2] as usize, words[4])))
        }
        3 => {
            words[2] == 0x8000_0000
                && words[3] == 3
                && in_range(0, words[4])
                && in_range(1, words[5])
        }
        _ => false,
    }
}

#[cfg(test)]
#[derive(Clone, Copy)]
struct N1ObservedSlot {
    frame: u64,
    kind: u64,
    place: u64,
    state: u64,
    image: [u64; 8],
}

/// Non-owning replay of actual predecessor slot/operand observations. Its
/// fixed records are independently reconciled with every captured snapshot;
/// it is not an N1 generation, operation-template, or semantic-view seal.
#[cfg(test)]
struct N1ObservedState {
    slots: Vec<N1ObservedSlot>,
    operands: Vec<[u64; 8]>,
    capacity: usize,
    drain: Option<(usize, usize)>,
    intake: Option<(u64, usize, usize)>,
}

#[cfg(test)]
#[allow(clippy::collapsible_if)]
impl N1ObservedState {
    fn apply(&mut self, h: [u64; 8], before: [u64; 8], after: [u64; 8], work: &mut Work) -> Valid {
        let tag = h[1];
        if self.drain.is_some() && tag != 12 {
            return Err(Incomplete::InvalidState);
        }
        if self.intake.is_some() && !matches!(tag, 6 | 13) {
            return Err(Incomplete::InvalidState);
        }
        match tag {
            7 => {
                require(
                    h[4] as usize == self.operands.len() && self.operands.len() < self.capacity,
                )?;
                self.operands.push(after);
            }
            8 => {
                require(
                    h[4] as usize + 1 == self.operands.len()
                        && self.operands.last() == Some(&before),
                )?;
                self.operands.pop();
            }
            12 => {
                let index = usize::try_from(h[4]).map_err(|_| Incomplete::InvalidState)?;
                let (start, next) = self.drain.unwrap_or((index, index));
                require(index == next && self.operands.get(index) == Some(&before))?;
                let next = next.checked_add(1).ok_or(Incomplete::Work)?;
                if next == start.checked_add(2).ok_or(Incomplete::Work)? {
                    require(next == self.operands.len())?;
                    self.operands.truncate(start);
                    self.drain = None;
                } else {
                    self.drain = Some((start, next));
                }
            }
            13 => {
                let (frame, start, count) = self.intake.take().ok_or(Incomplete::InvalidState)?;
                require(
                    h[2] == frame
                        && h[4] as usize == start
                        && h[5] as usize == count
                        && start.checked_add(count) == Some(self.operands.len()),
                )?;
                self.operands.truncate(start);
            }
            10 => {
                // Frame retirement is the actual physical removal. N1's
                // semantic vacate/transfer events still need plan replay.
                for _ in &self.slots {
                    work.spend()?;
                }
                self.slots.retain(|slot| slot.frame != h[2]);
            }
            1..=6 | 9 | 11 => {
                let mut found = None;
                for (index, slot) in self.slots.iter().enumerate() {
                    work.spend()?;
                    if slot.frame == h[2] && slot.kind == h[3] && slot.place == h[4] {
                        if found.replace(index).is_some() {
                            return Err(Incomplete::InvalidState);
                        }
                    }
                }
                if matches!(tag, 1 | 6) {
                    require(found.is_none() && self.slots.len() < self.capacity)?;
                    if tag == 6 {
                        let source = usize::try_from(h[5]).map_err(|_| Incomplete::InvalidState)?;
                        require(self.operands.get(source) == Some(&after))?;
                        let (frame, start, count) = self.intake.unwrap_or((h[2], source, 0));
                        require(
                            h[2] == frame
                                && source == start.checked_add(count).ok_or(Incomplete::Work)?,
                        )?;
                        self.intake =
                            Some((frame, start, count.checked_add(1).ok_or(Incomplete::Work)?));
                    }
                    self.slots.push(N1ObservedSlot {
                        frame: h[2],
                        kind: h[3],
                        place: h[4],
                        state: h[7],
                        image: after,
                    });
                } else {
                    let slot = self
                        .slots
                        .get_mut(found.ok_or(Incomplete::InvalidState)?)
                        .ok_or(Incomplete::InvalidState)?;
                    require(slot.state == h[6] && slot.image == before)?;
                    if !matches!(tag, 2 | 11) {
                        slot.state = h[7];
                        slot.image = after;
                    }
                }
            }
            _ => return Err(Incomplete::InvalidState),
        }
        Ok(())
    }
}

#[cfg(test)]
fn n1_image_matches_value(image: [u64; 8], records: &[Record], value: usize) -> bool {
    let at = |delta: usize| {
        value
            .checked_add(delta)
            .and_then(|i| records.get(i))
            .copied()
    };
    match image[1] {
        1 => matches!(at(0), Some(Record::Bool(v)) if u64::from(v) == image[4]),
        2 if image[2] == 0xffff_fffd => {
            matches!(at(0), Some(Record::Raw(v)) if v as u64 == image[4])
        }
        2 => {
            matches!(at(0), Some(Record::Range(id, v)) if id.0 as u64 == image[2] && v as u64 == image[4])
        }
        3 => matches!((at(0), at(1), at(2), at(3), at(4), at(5)), (
            Some(Record::Meta(Part::Record, record)),
            Some(Record::Meta(Part::Field, first)), Some(Record::Range(first_ty, first_value)),
            Some(Record::Meta(Part::Field, second)), Some(Record::Range(second_ty, second_value)), Some(Record::End))
            if record[0] == 0 && first[0] == 0 && second[0] == 1
                && first_ty.0 == 0 && second_ty.0 == 1
                && first_value as u64 == image[4] && second_value as u64 == image[5]),
        _ => false,
    }
}

#[cfg(test)]
struct N1RecordMoveSource {
    site: contract::Site,
    origin: Origin,
    cursor: usize,
}

#[cfg(test)]
fn n1_record_move_source(
    contract: &contract::Contract<'_>,
    ordinal: usize,
    expression: &TypedExpr,
    work: &mut Work,
) -> Valid<N1RecordMoveSource> {
    work.spend()?;
    let site = *contract
        .sites()
        .get(ordinal)
        .ok_or(Incomplete::InvalidState)?;
    require(site.role == contract::Role::Expression && site.origin == expression.span)?;
    let mut source = None;
    for (function_index, function) in contract.executable.mir.functions().iter().enumerate() {
        work.spend()?;
        if function.function() != site.function {
            continue;
        }
        for (block_index, (block_id, block)) in function.blocks().enumerate() {
            work.spend()?;
            if block_id != site.block {
                continue;
            }
            let (origin, cursor) = if let Some(statement) = block.statements().get(site.statement) {
                (
                    Origin {
                        kind: OriginKind::Statement,
                        span: contract::statement_span(statement),
                    },
                    site.statement.checked_add(1).ok_or(Incomplete::Work)?,
                )
            } else {
                require(site.statement == block.statements().len())?;
                work.spend()?;
                let origin = *contract
                    .executable
                    .origins
                    .get(function_index)
                    .and_then(|origins| origins.get(block_index))
                    .ok_or(Incomplete::InvalidState)?;
                (origin, site.statement)
            };
            require(
                source
                    .replace(N1RecordMoveSource {
                        site,
                        origin,
                        cursor,
                    })
                    .is_none(),
            )?;
        }
    }
    source.ok_or(Incomplete::InvalidState)
}

#[cfg(test)]
thread_local! {
    static N1_LET_COMMIT_GUARD_REACHED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static N1_LET_DUPLICATE_REJECTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static N1_MISSING_WITNESS_AT_CUT: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

/// Restore the predecessor vocabulary in order. This is deliberately not an
/// N1 replay proof: it validates the extra rows' bounded framing and immediate
/// source associations, while N1 still has to prove their full queue, value,
/// generation, transition, and terminal relationships before sealing a view.
#[cfg(test)]
#[allow(clippy::collapsible_if, clippy::type_complexity)]
fn n1_predecessor_projection(
    capture: &Capture,
    contract: &contract::Contract<'_>,
    limits: ComparisonLimits,
    work: &mut Work,
) -> Result<Option<N1PredecessorProjection>, Incomplete> {
    N1_LET_COMMIT_GUARD_REACHED.with(|flag| flag.set(false));
    N1_LET_DUPLICATE_REJECTED.with(|flag| flag.set(false));
    N1_MISSING_WITNESS_AT_CUT.with(|flag| flag.set(None));
    let Some(Record::Meta(Part::N1Marker, marker)) = capture.records.first().copied() else {
        return Ok(None);
    };
    require(marker == [1, 0, 0, 0, 0, 0, 0, 0])?;
    if capture.records.len() > limits.records {
        return Err(Incomplete::Records);
    }
    // Count and filter are separate passes; both are charged.
    work.0 = work
        .0
        .checked_sub(capture.records.len())
        .ok_or(Incomplete::Work)?;
    let mut count = 0usize;
    let mut pushes = 0usize;
    let mut transitions = 0usize;
    let mut builders = 0usize;
    let mut queue_record = false;
    for record in &capture.records {
        match *record {
            Record::Meta(Part::N1QueuePush, _) => {
                require(!queue_record)?;
                queue_record = true;
                pushes = pushes.checked_add(1).ok_or(Incomplete::Work)?;
            }
            Record::Meta(Part::N1QueueEnd, _) => {
                require(queue_record)?;
                queue_record = false;
            }
            Record::Meta(Part::N1SlotTransition, _) => {
                transitions = transitions.checked_add(1).ok_or(Incomplete::Work)?;
            }
            Record::Meta(Part::N1Builder, _) => {
                builders = builders.checked_add(1).ok_or(Incomplete::Work)?;
                if builders > limits.nodes {
                    return Err(Incomplete::Records);
                }
            }
            _ => (),
        }
        if queue_record
            || matches!(
                record,
                Record::Meta(
                    Part::N1QueueEnd
                        | Part::N1TaskOriginA
                        | Part::N1TaskOriginB
                        | Part::N1SlotTransition
                        | Part::N1SlotBefore
                        | Part::N1SlotAfter
                        | Part::N1Marker
                        | Part::N1Builder
                        | Part::N1Pending
                        | Part::N1ValueCut,
                    _
                )
            )
        {
            count = count.checked_add(1).ok_or(Incomplete::Work)?;
        }
    }
    require(!queue_record)?;
    // Reject an insufficient observation budget before attempting either
    // allocation. The post-allocation check below additionally accounts for
    // an allocator returning more capacity than was requested.
    let predecessor_len = capture
        .records
        .len()
        .checked_sub(count)
        .ok_or(Incomplete::Work)?;
    let queue_capacity = pushes.min(limits.nodes);
    let state_capacity = transitions.min(limits.nodes);
    let minimum = predecessor_len
        .checked_mul(size_of::<Record>())
        .and_then(|n| {
            count
                .checked_mul(size_of::<usize>())
                .and_then(|m| n.checked_add(m))
        })
        .and_then(|n| {
            queue_capacity
                .checked_mul(size_of::<(usize, usize, usize)>())
                .and_then(|m| n.checked_add(m))
        })
        .and_then(|n| {
            state_capacity
                .checked_mul(size_of::<N1ObservedSlot>() + size_of::<[u64; 8]>())
                .and_then(|m| n.checked_add(m))
        })
        .and_then(|n| {
            builders
                .checked_mul(size_of::<N1ConstructorWitnessIndex>())
                .and_then(|m| n.checked_add(m))
        })
        .ok_or(Incomplete::Work)?;
    if minimum > limits.storage {
        return Err(Incomplete::UncoveredState);
    }
    let mut predecessor = Vec::new();
    let mut indices = Vec::new();
    let mut queue: Vec<(usize, usize, usize)> = Vec::new();
    let mut slots: Vec<N1ObservedSlot> = Vec::new();
    let mut operands: Vec<[u64; 8]> = Vec::new();
    let mut constructor_witnesses = Vec::new();
    predecessor
        .try_reserve_exact(predecessor_len)
        .map_err(|_| Incomplete::Allocation)?;
    indices
        .try_reserve_exact(count)
        .map_err(|_| Incomplete::Allocation)?;
    queue
        .try_reserve_exact(queue_capacity)
        .map_err(|_| Incomplete::Allocation)?;
    slots
        .try_reserve_exact(state_capacity)
        .map_err(|_| Incomplete::Allocation)?;
    operands
        .try_reserve_exact(state_capacity)
        .map_err(|_| Incomplete::Allocation)?;
    constructor_witnesses
        .try_reserve_exact(builders)
        .map_err(|_| Incomplete::Allocation)?;
    let allocated = predecessor
        .capacity()
        .checked_mul(size_of::<Record>())
        .and_then(|n| {
            indices
                .capacity()
                .checked_mul(size_of::<usize>())
                .and_then(|m| n.checked_add(m))
        })
        .and_then(|n| {
            queue
                .capacity()
                .checked_mul(size_of::<(usize, usize, usize)>())
                .and_then(|m| n.checked_add(m))
        })
        .and_then(|n| {
            slots
                .capacity()
                .checked_mul(size_of::<N1ObservedSlot>())
                .and_then(|m| n.checked_add(m))
        })
        .and_then(|n| {
            operands
                .capacity()
                .checked_mul(size_of::<[u64; 8]>())
                .and_then(|m| n.checked_add(m))
        })
        .and_then(|n| {
            constructor_witnesses
                .capacity()
                .checked_mul(size_of::<N1ConstructorWitnessIndex>())
                .and_then(|m| n.checked_add(m))
        })
        .ok_or(Incomplete::Work)?;
    if allocated > limits.storage {
        return Err(Incomplete::UncoveredState);
    }
    let mut observed = N1ObservedState {
        slots,
        operands,
        capacity: state_capacity,
        drain: None,
        intake: None,
    };
    let mut action_frame = None;
    let mut action_kind = None;
    let mut action_destination: Option<(u64, hir::Place, Option<(hir::RecordId, hir::FieldId)>)> =
        None;
    let mut action_invoke: Option<(u64, u64)> = None;
    let mut intake_count = 0usize;
    let mut intake_truncated = false;
    let mut commit_operand: Option<[u64; 8]> = None;
    let mut commit_observed = false;
    let mut selected_read_result = None;
    let mut expected_read: Option<(u64, u64, u64, u64)> = None;
    let mut selected_read_seen = false;
    let mut record_move_source: Option<N1RecordMoveSource> = None;
    let mut record_move_transition = None;
    let mut record_move_frame_seen = false;
    let mut expression_gate_passed = false;
    let mut last_storage_affordable = None;
    let mut return_value_pushed = false;
    let mut return_frame_retired = false;
    let mut short_left = None;
    let mut short_pushes = 0usize;
    let mut action_operand_index = None;
    let mut record_action: Option<(u64, u64, [u64; 2])> = None;
    let mut tail: [Option<(u64, u64)>; 2] = [None, None];
    let mut tail_indices: [Option<usize>; 2] = [None, None];
    let mut record_cut_index = None;
    let mut record_removal_index = None;
    let mut top_bool: Option<bool> = None;
    let mut in_snapshot = false;
    let mut storage_cut = false;
    let mut storage_bytes = None;
    let mut builder_required = false;
    let mut builder_index = 0usize;
    let mut builder_mask = 0u64;
    let mut builder_values = [0u64; 2];
    let mut pending_frame: Option<u64> = None;
    let mut pending_words: Option<[u64; 8]> = None;
    let mut pending_cut_seen = false;
    let mut pending_affordable: Option<bool> = None;
    let mut failed_publication = false;
    let mut published_words: Option<[u64; 8]> = None;
    let mut snapshot_cut: Option<Cut> = None;
    let mut snapshot_terminal = false;
    let mut last_operand_index = None;
    let mut require_value_on_success = false;
    let mut saw_value = false;
    let mut skip_queue_until = None;
    let mut snapshot_queue_index = 0usize;
    let mut snapshot_origin_seen = false;
    let mut snapshot_frame = None;
    let mut snapshot_function = None;
    let mut snapshot_slot_count = 0usize;
    let mut snapshot_operand_count = 0usize;
    let mut snapshot_start = None;
    let mut last_snapshot = None;
    let mut selected_origin = None;
    let mut executing_task = None;
    let mut seen_executing = false;
    let mut root_push_seen = false;
    let mut root_retired = false;
    let mut root_delivery_ready = false;
    let mut root_delivery_seen = false;
    let mut root_delivery_image = None;
    let mut expected_reinitialization: Option<(u64, u64, crate::lexer::Span)> = None;
    let mut reinitialization_seen = false;
    let mut continuing_drive_seen = false;
    let mut let_commit_queued = false;
    let mut lookup_cut_seen = false;
    let mut lookup_snapshot = false;
    let mut lookup_frame_seen = false;
    let mut lookup_capacity = None;
    let mut lookup_slot_count = 0usize;
    let mut lookup_local_seen = false;
    let mut reused_lookup_requires_witness = false;
    for (index, record) in capture.records.iter().copied().enumerate() {
        work.spend()?;
        if record_move_transition == Some(index) {
            require(
                matches!(record, Record::Meta(Part::N1SlotTransition, words) if words[1] == 3),
            )?;
        }
        if let Some(end) = skip_queue_until {
            require(index <= end)?;
            indices.push(index);
            if index == end {
                skip_queue_until = None;
            }
            continue;
        }
        match record {
            Record::Meta(Part::N1QueuePush, words) => {
                require(
                    !in_snapshot
                        && words == [1, ABSENT, ABSENT, ABSENT, ABSENT, ABSENT, ABSENT, ABSENT],
                )?;
                if executing_task.is_some() && action_kind == Some(1) {
                    require(expression_gate_passed)?;
                }
                if executing_task.is_some() && action_kind == Some(8) {
                    require(short_left == Some(true) && short_pushes == 0)?;
                    short_pushes = 1;
                }
                if executing_task.is_none() {
                    require(!seen_executing && !root_push_seen && queue.is_empty())?;
                    root_push_seen = true;
                }
                let origin = index.checked_add(1).ok_or(Incomplete::Work)?;
                require(
                    matches!(
                        capture.records.get(origin),
                        Some(Record::Meta(Part::N1TaskOriginA, _))
                    ) && matches!(
                        capture.records.get(origin + 1),
                        Some(Record::Meta(Part::N1TaskOriginB, _))
                    ),
                )?;
                let start = origin.checked_add(2).ok_or(Incomplete::Work)?;
                let mut end = start;
                loop {
                    work.spend()?;
                    match capture.records.get(end).copied() {
                        Some(Record::Meta(Part::N1QueueEnd, end_words)) => {
                            require(end_words == words)?;
                            break;
                        }
                        Some(Record::Meta(
                            Part::N1QueuePush
                            | Part::N1Marker
                            | Part::N1Builder
                            | Part::N1Pending
                            | Part::N1ValueCut,
                            _,
                        ))
                        | None => return Err(Incomplete::InvalidState),
                        _ => end = end.checked_add(1).ok_or(Incomplete::Work)?,
                    }
                }
                require(
                    end >= start.checked_add(3).ok_or(Incomplete::Work)?
                        && matches!(capture.records.get(start), Some(Record::Continuation(_)))
                        && matches!(
                            capture.records.get(start + 1),
                            Some(Record::Meta(Part::Task, _))
                        )
                        && capture.records.get(end - 1) == Some(&Record::End),
                )?;
                // A Drive reaches its Let only *after* scheduling its own
                // continuing Drive. Bind that one earlier push to the actual
                // selected frame and the original MIR statement origin; no
                // Commit or initializer work may precede reinitialization.
                if executing_task.is_some() && action_kind == Some(0) && !reinitialization_seen {
                    if let Some((frame, _, span)) = expected_reinitialization {
                        // Three eight-word descriptors plus frame and length.
                        for _ in 0..26 {
                            work.spend()?;
                        }
                        require(
                            !continuing_drive_seen
                                && !lookup_cut_seen
                                && capture.records.get(origin)
                                    == Some(&Record::Meta(
                                        Part::N1TaskOriginA,
                                        [
                                            1,
                                            2,
                                            span.line as u64,
                                            span.column as u64,
                                            span.start as u64,
                                            span.end as u64,
                                            0,
                                            0,
                                        ],
                                    ))
                                && capture.records.get(origin + 1)
                                    == Some(&Record::Meta(
                                        Part::N1TaskOriginB,
                                        [1, 0, 0, 0, 0, 0, 0, 0],
                                    ))
                                && capture.records.get(start) == Some(&Record::Continuation(frame))
                                && capture.records.get(start + 1)
                                    == Some(&Record::Meta(
                                        Part::Task,
                                        [0, ABSENT, ABSENT, ABSENT, ABSENT, ABSENT, ABSENT, ABSENT],
                                    ))
                                && end == start.checked_add(3).ok_or(Incomplete::Work)?,
                        )?;
                        continuing_drive_seen = true;
                    }
                }
                // The selected Let queues its Commit immediately after the
                // reinitialization, although task allocation can first emit
                // a fallible storage cut. Bind the actual push to the MIR
                // statement rather than trusting the later task descriptor.
                if executing_task.is_some() && action_kind == Some(0) && reinitialization_seen {
                    if let Some((frame, local, span)) = expected_reinitialization {
                        if !let_commit_queued {
                            N1_LET_COMMIT_GUARD_REACHED.with(|flag| flag.set(true));
                            for _ in 0..35 {
                                work.spend()?;
                            }
                            require(
                                capture.records.get(origin)
                                    == Some(&Record::Meta(
                                        Part::N1TaskOriginA,
                                        [
                                            1,
                                            2,
                                            span.line as u64,
                                            span.column as u64,
                                            span.start as u64,
                                            span.end as u64,
                                            0,
                                            0,
                                        ],
                                    ))
                                    && capture.records.get(origin + 1)
                                        == Some(&Record::Meta(
                                            Part::N1TaskOriginB,
                                            [1, 0, 0, 0, 0, 0, 0, 0],
                                        ))
                                    && capture.records.get(start)
                                        == Some(&Record::Continuation(frame))
                                    && capture.records.get(start + 1)
                                        == Some(&Record::Meta(
                                            Part::Task,
                                            [
                                                11, ABSENT, ABSENT, ABSENT, ABSENT, ABSENT, ABSENT,
                                                ABSENT,
                                            ],
                                        ))
                                    && capture.records.get(start + 2)
                                        == Some(&Record::Destination(
                                            frame,
                                            hir::Place::Local(hir::LocalId(
                                                usize::try_from(local)
                                                    .map_err(|_| Incomplete::InvalidState)?,
                                            )),
                                            None,
                                        ))
                                    && end == start.checked_add(4).ok_or(Incomplete::Work)?,
                            )?;
                            let_commit_queued = true;
                        } else {
                            // Scheduling an initializer cannot enqueue another
                            // Commit in this same Drive action.
                            work.spend()?;
                            if matches!(capture.records.get(start + 1),
                                Some(Record::Meta(Part::Task, words)) if words[0] == 11)
                            {
                                N1_LET_DUPLICATE_REJECTED.with(|flag| flag.set(true));
                            }
                            require(!matches!(capture.records.get(start + 1),
                                Some(Record::Meta(Part::Task, words)) if words[0] == 11))?;
                        }
                    }
                }
                if queue.len() == queue_capacity {
                    return Err(Incomplete::UncoveredState);
                }
                queue.push((origin, start, end));
                indices.push(index);
                skip_queue_until = Some(end);
            }
            Record::Meta(Part::N1QueueEnd, _) => return Err(Incomplete::InvalidState),
            Record::Meta(Part::N1TaskOriginA, _) => {
                let second = index.checked_add(1).ok_or(Incomplete::Work)?;
                require(matches!(
                    capture.records.get(second),
                    Some(Record::Meta(Part::N1TaskOriginB, _))
                ))?;
                let origin_pair = capture
                    .records
                    .get(index..index + 2)
                    .ok_or(Incomplete::InvalidState)?;
                if in_snapshot {
                    let (origin, _, _) = *queue
                        .get(snapshot_queue_index)
                        .ok_or(Incomplete::InvalidState)?;
                    require(
                        !snapshot_origin_seen
                            && capture.records.get(origin..origin + 2) == Some(origin_pair)
                            && matches!(
                                capture.records.get(index + 2),
                                Some(Record::Continuation(_))
                            ),
                    )?;
                    snapshot_origin_seen = true;
                } else {
                    require(
                        selected_origin.is_none()
                            && matches!(capture.records.get(index + 2), Some(Record::Executing)),
                    )?;
                    selected_origin = Some(index);
                }
                indices.push(index);
                skip_queue_until = Some(second);
            }
            Record::Meta(Part::N1TaskOriginB, _) => return Err(Incomplete::InvalidState),
            Record::Meta(Part::N1SlotTransition, header) => {
                let root_delivery = header[1] == 8 && header[2] == ABSENT;
                if reused_lookup_requires_witness {
                    require(header[1] == 9)?;
                }
                require(
                    !in_snapshot
                        && (executing_task.is_some() || root_delivery)
                        && header[0] == 1
                        && (1..=13).contains(&header[1])
                        && (header[2] != ABSENT || root_delivery)
                        && header[3] <= 2
                        && header[4] != ABSENT,
                )?;
                let next = index.checked_add(1).ok_or(Incomplete::Work)?;
                let end = index.checked_add(2).ok_or(Incomplete::Work)?;
                let Some(Record::Meta(Part::N1SlotBefore, before)) =
                    capture.records.get(next).copied()
                else {
                    return Err(Incomplete::InvalidState);
                };
                let Some(Record::Meta(Part::N1SlotAfter, after)) =
                    capture.records.get(end).copied()
                else {
                    return Err(Incomplete::InvalidState);
                };
                for _ in 0..6 {
                    work.spend()?;
                }
                require(
                    n1_slot_image_shape(before, header[6], contract)
                        && n1_slot_image_shape(after, header[7], contract),
                )?;
                let tag = header[1];
                let action = action_kind.ok_or(Incomplete::InvalidState)?;
                if matches!(tag, 2 | 3 | 11) {
                    require(expression_gate_passed)?;
                }
                if matches!(tag, 1 | 3 | 4 | 5 | 6 | 9 | 12 | 13) {
                    require(last_storage_affordable == Some(true))?;
                }
                if tag == 3 {
                    require(record_move_transition.take() == Some(index))?;
                }
                if tag == 7 {
                    require(published_words.is_some())?;
                }
                if root_delivery {
                    require(
                        executing_task.is_none()
                            && root_delivery_ready
                            && !root_delivery_seen
                            && queue.is_empty()
                            && header[4] == 0
                            && action == 14,
                    )?;
                    root_delivery_seen = true;
                    root_delivery_image = Some(before);
                }
                let permitted_action = match tag {
                    1 => matches!(action, 0 | 11),
                    2 | 3 | 11 => action == 1,
                    4 | 5 => action == 11,
                    6 => action == 10,
                    7 => matches!(action, 1 | 7 | 8 | 9 | 14),
                    8 => matches!(action, 7 | 8 | 11 | 13 | 14),
                    9 => action == 0,
                    10 => action == 14,
                    12 => action == 9,
                    13 => action == 10,
                    _ => false,
                };
                require(permitted_action)?;
                if !root_delivery && !matches!(tag, 6 | 13) {
                    require(action_frame == Some(header[2]))?;
                }
                match tag {
                    1 => {
                        require(
                            matches!(header[3], 1 | 2)
                                && header[5] == ABSENT
                                && header[6] == 255
                                && header[7] == 0,
                        )?;
                        match action {
                            0 => require(
                                continuing_drive_seen
                                    && lookup_cut_seen
                                    && !reinitialization_seen
                                    && header[3] == 2
                                    && expected_reinitialization
                                        .map(|(frame, local, _)| (frame, local))
                                        == Some((header[2], header[4])),
                            )?,
                            11 => {
                                let (frame, place, _) =
                                    action_destination.ok_or(Incomplete::InvalidState)?;
                                let (kind, id) = match place {
                                    hir::Place::Parameter(id) => (1, id.0 as u64),
                                    hir::Place::Local(id) => (2, id.0 as u64),
                                };
                                require(
                                    !commit_observed
                                        && (header[2], header[3], header[4]) == (frame, kind, id),
                                )?;
                            }
                            _ => return Err(Incomplete::InvalidState),
                        }
                    }
                    2 => require(
                        matches!(header[3], 1 | 2)
                            && header[5] == ABSENT
                            && header[6] == 1
                            && header[7] == 1
                            && before == after,
                    )?,
                    3 => require(
                        matches!(header[3], 1 | 2)
                            && header[5] == ABSENT
                            && header[6] == 1
                            && matches!(header[7], 2 | 3),
                    )?,
                    4 => require(
                        matches!(header[3], 1 | 2)
                            && header[5] == ABSENT
                            && header[6] != 255
                            && header[7] == 1,
                    )?,
                    5 => {
                        require(
                            matches!(header[3], 1 | 2)
                                && header[5] < 2
                                && header[6] == 1
                                && header[7] == 1
                                && before[1] == 3
                                && after[1] == 3,
                        )?;
                        let other = if header[5] == 0 { 5 } else { 4 };
                        require(before[other] == after[other])?;
                    }
                    6 => require(
                        header[3] == 1 && header[5] != ABSENT && header[6] == 255 && header[7] == 1,
                    )?,
                    7 => require(
                        header[3] == 0 && header[5] == ABSENT && header[6] == 255 && header[7] == 1,
                    )?,
                    8 => require(
                        header[3] == 0 && header[5] == ABSENT && header[6] == 1 && header[7] == 255,
                    )?,
                    9 => require(
                        header[3] == 2
                            && header[5] == ABSENT
                            && header[6] != 255
                            && header[7] == 0
                            && expected_reinitialization.map(|(frame, local, _)| (frame, local))
                                == Some((header[2], header[4]))
                            && continuing_drive_seen
                            && lookup_cut_seen
                            && !reinitialization_seen,
                    )?,
                    10 => require(
                        header[3] == 0
                            && header[4] == 0
                            && header[5] != ABSENT
                            && header[6] == 255
                            && header[7] == 255
                            && snapshot_frame == Some(header[2])
                            && snapshot_function == Some(header[5])
                            && return_value_pushed
                            && !return_frame_retired,
                    )?,
                    11 => {
                        require(
                            matches!(header[3], 1 | 2)
                                && header[5] < 2
                                && header[6] == 1
                                && header[7] == 1
                                && before[1] == 3
                                && after[1] == 2
                                && after[2] == header[5]
                                && after[4] == before[4 + header[5] as usize],
                        )?;
                    }
                    12 => require(
                        header[3] == 0
                            && header[5] < 2
                            && header[6] == 1
                            && header[7] == 255
                            && before[1] == 2
                            && before[2] == header[5],
                    )?,
                    13 => require(
                        header[3] == 0
                            && header[5] > 0
                            && header[5] != ABSENT
                            && header[6] == 255
                            && header[7] == 255,
                    )?,
                    _ => return Err(Incomplete::InvalidState),
                }
                if tag == 7 && action == 14 {
                    require(!return_value_pushed)?;
                    return_value_pushed = true;
                }
                if tag == 10 {
                    return_frame_retired = true;
                }
                if tag == 6 {
                    let (function, count) = action_invoke.ok_or(Incomplete::InvalidState)?;
                    let function = FunctionId(
                        usize::try_from(function).map_err(|_| Incomplete::InvalidState)?,
                    );
                    let definition = contract
                        .executable
                        .program
                        .functions()
                        .get(function.0)
                        .and_then(|function| function.as_ordinary())
                        .ok_or(Incomplete::InvalidState)?;
                    require(definition.parameters.len() as u64 == count && !intake_truncated)?;
                    let parameter = definition
                        .parameters
                        .get(intake_count)
                        .ok_or(Incomplete::InvalidState)?;
                    require(parameter.0 as u64 == header[4])?;
                    intake_count = intake_count.checked_add(1).ok_or(Incomplete::Work)?;
                }
                if tag == 13 {
                    require(!intake_truncated && intake_count == header[5] as usize)?;
                    intake_truncated = true;
                }
                if tag == 12 {
                    let (_, _, fields) = record_action.ok_or(Incomplete::InvalidState)?;
                    require(
                        builder_index < fields.len()
                            && header[5] == fields[builder_index]
                            && record_cut_index.is_some()
                            && record_removal_index.is_none(),
                    )?;
                    record_removal_index = Some(index);
                }
                if tag == 9 {
                    reinitialization_seen = true;
                    reused_lookup_requires_witness = false;
                }
                if matches!(tag, 4 | 5) {
                    require(!commit_observed)?;
                    let operand = commit_operand.take().ok_or(Incomplete::InvalidState)?;
                    let (frame, place, field) =
                        action_destination.ok_or(Incomplete::InvalidState)?;
                    let (kind, id) = match place {
                        hir::Place::Parameter(id) => (1, id.0 as u64),
                        hir::Place::Local(id) => (2, id.0 as u64),
                    };
                    require(header[2] == frame && header[3] == kind && header[4] == id)?;
                    match (tag, field) {
                        (4, None) => require(operand == after)?,
                        (5, Some((record, field))) => require(
                            record.0 == 0
                                && field.0 as u64 == header[5]
                                && operand[1] == 2
                                && operand[2] == header[5]
                                && operand[4] == after[4 + field.0],
                        )?,
                        _ => return Err(Incomplete::InvalidState),
                    }
                    commit_observed = true;
                }
                if tag == 8 && !root_delivery && action == 11 {
                    if commit_operand.replace(before).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
                if matches!(tag, 2 | 3 | 11) {
                    require(
                        expected_read == Some((tag, header[3], header[4], header[5]))
                            && !selected_read_seen,
                    )?;
                    selected_read_seen = true;
                    let read_value = if tag == 3 { before } else { after };
                    if selected_read_result.replace(read_value).is_some() {
                        return Err(Incomplete::InvalidState);
                    }
                }
                if tag == 7 && action == 1 {
                    if let Some(read_value) = selected_read_result.take() {
                        require(read_value == after)?;
                    }
                }
                if tag == 10 && header[5] == contract.entry().0 as u64 {
                    require(!root_retired)?;
                    root_retired = true;
                }
                observed.apply(header, before, after, work)?;
                indices.push(index);
                skip_queue_until = Some(end);
            }
            Record::Meta(Part::N1SlotBefore | Part::N1SlotAfter, _) => {
                return Err(Incomplete::InvalidState)
            }
            Record::Meta(Part::N1Marker, words) => {
                require(index == 0 && words == [1, 0, 0, 0, 0, 0, 0, 0])?;
                indices.push(index);
            }
            Record::Meta(Part::N1Builder, words) => {
                require(!in_snapshot && storage_cut && words[0] == 1 && builder_index < 2)?;
                let (frame, record_id, fields) = record_action.ok_or(Incomplete::InvalidState)?;
                let (range_type, value) = tail[builder_index].ok_or(Incomplete::InvalidState)?;
                let field = fields[builder_index];
                require(field < 2 && builder_mask & (1 << field) == 0)?;
                builder_mask |= 1 << field;
                builder_values[field as usize] = value;
                require(
                    words
                        == [
                            1,
                            frame,
                            record_id,
                            field,
                            range_type,
                            value,
                            (builder_index + 1) as u64,
                            builder_mask,
                        ],
                )?;
                // Keep only positions in this borrowed capture. The source
                // value remains the actual operand in the pre-drain snapshot;
                // the later builder/final record cannot substitute for it.
                let action = executing_task.ok_or(Incomplete::InvalidState)?;
                let cut = record_cut_index.ok_or(Incomplete::InvalidState)?;
                let operand = tail_indices[builder_index].ok_or(Incomplete::InvalidState)?;
                let removal = record_removal_index
                    .take()
                    .ok_or(Incomplete::InvalidState)?;
                require(
                    cut < operand
                        && operand < removal
                        && removal < index
                        && constructor_witnesses.len() < builders,
                )?;
                constructor_witnesses.push(N1ConstructorWitnessIndex {
                    action,
                    cut,
                    operand,
                    removal,
                    builder: index,
                    ordinal: builder_index,
                    pending: None,
                });
                builder_index += 1;
                indices.push(index);
            }
            Record::Meta(Part::N1Pending, words) => {
                require(!in_snapshot && words[0] == 1 && words[7] == 0)?;
                require(pending_frame.is_none() && published_words.is_none())?;
                if record_move_source.is_some() {
                    require(selected_read_seen && record_move_transition.is_none())?;
                }
                if builder_required {
                    require(builder_index == 2)?;
                }
                require(action_frame == Some(words[1]))?;
                match words[2] {
                    1 => require(
                        words[3] == ABSENT && words[4] <= 1 && words[5] == 0 && words[6] == 0,
                    )?,
                    2 => require(words[3] < 3 && words[5] == 0 && words[6] == 0)?,
                    3 => require(words[3] == ABSENT && words[5] == 0 && words[6] == 0)?,
                    4 => {
                        require(words[3] == 0 && words[6] == 3)?;
                        if let Some((frame, record, _)) = record_action {
                            require(
                                builder_index == 2
                                    && builder_mask == 3
                                    && words[1] == frame
                                    && words[3] == record
                                    && words[4] == builder_values[0]
                                    && words[5] == builder_values[1],
                            )?;
                            let action = executing_task.ok_or(Incomplete::InvalidState)?;
                            let start = constructor_witnesses
                                .len()
                                .checked_sub(2)
                                .ok_or(Incomplete::InvalidState)?;
                            for (ordinal, witness) in
                                constructor_witnesses[start..].iter_mut().enumerate()
                            {
                                work.spend()?;
                                require(
                                    witness.action == action
                                        && witness.ordinal == ordinal
                                        && witness.pending.is_none(),
                                )?;
                                witness.pending = Some(index);
                            }
                        }
                    }
                    _ => return Err(Incomplete::InvalidState),
                }
                // Return and short-circuit directly transfer an actually
                // observed predecessor operand. Check that provenance even
                // if the following storage cut fails and the local is dropped.
                if matches!(action_kind, Some(5 | 8 | 14)) {
                    let operand = action_operand_index.ok_or(Incomplete::InvalidState)?;
                    for _ in 0..7 {
                        work.spend()?;
                    }
                    require(n1_value_matches_operand(words, &capture.records, operand))?;
                }
                require(matches!(
                    capture.records.get(index + 1),
                    Some(Record::Cut(Cut::Storage(_), ..))
                ))?;
                pending_frame = Some(words[1]);
                pending_words = Some(words);
                pending_cut_seen = false;
                pending_affordable = None;
                saw_value = true;
                indices.push(index);
            }
            Record::Meta(Part::N1ValueCut, words) => {
                require(!in_snapshot && pending_cut_seen && pending_frame == Some(words[1]))?;
                require(words[0] == 1 && words[2] <= 1 && words[3..].iter().all(|n| *n == 0))?;
                let affordable = pending_affordable.ok_or(Incomplete::InvalidState)?;
                if !affordable {
                    require(words[2] == 0)?;
                }
                failed_publication = words[2] == 0;
                if words[2] == 1 {
                    published_words = pending_words;
                }
                pending_frame = None;
                pending_words = None;
                pending_cut_seen = false;
                pending_affordable = None;
                indices.push(index);
            }
            other => {
                match other {
                    Record::Executing => {
                        require(
                            pending_frame.is_none()
                                && published_words.is_none()
                                && !failed_publication,
                        )?;
                        require(executing_task.replace(index).is_none())?;
                        seen_executing = true;
                        let (origin, start, end) = queue.pop().ok_or(Incomplete::InvalidState)?;
                        let selected = selected_origin.take().ok_or(Incomplete::InvalidState)?;
                        require(
                            capture.records.get(selected..selected + 2)
                                == capture.records.get(origin..origin + 2),
                        )?;
                        let length = end.checked_sub(start).ok_or(Incomplete::Work)?;
                        let executing_start = index.checked_add(1).ok_or(Incomplete::Work)?;
                        let executing_end = executing_start
                            .checked_add(length)
                            .ok_or(Incomplete::Work)?;
                        let actual = capture
                            .records
                            .get(executing_start..executing_end)
                            .ok_or(Incomplete::InvalidState)?;
                        let pushed = capture
                            .records
                            .get(start..end)
                            .ok_or(Incomplete::InvalidState)?;
                        for (expected, actual) in pushed.iter().zip(actual) {
                            work.spend()?;
                            require(expected == actual)?;
                        }
                        if builder_required {
                            require(builder_index == 2)?;
                        }
                        let Some(Record::Continuation(frame)) =
                            capture.records.get(index + 1).copied()
                        else {
                            return Err(Incomplete::InvalidState);
                        };
                        action_frame = Some(frame);
                        action_operand_index = last_operand_index;
                        action_kind = None;
                        action_destination = None;
                        action_invoke = None;
                        intake_count = 0;
                        intake_truncated = false;
                        expected_reinitialization = None;
                        reinitialization_seen = false;
                        continuing_drive_seen = false;
                        let_commit_queued = false;
                        lookup_cut_seen = false;
                        lookup_snapshot = false;
                        lookup_frame_seen = false;
                        lookup_capacity = None;
                        lookup_slot_count = 0;
                        lookup_local_seen = false;
                        reused_lookup_requires_witness = false;
                        commit_operand = None;
                        commit_observed = false;
                        selected_read_result = None;
                        expected_read = None;
                        selected_read_seen = false;
                        record_move_source = None;
                        record_move_frame_seen = false;
                        require(record_move_transition.is_none())?;
                        expression_gate_passed = false;
                        last_storage_affordable = None;
                        return_value_pushed = false;
                        return_frame_retired = false;
                        short_left = None;
                        short_pushes = 0;
                        record_action = None;
                        record_cut_index = None;
                        record_removal_index = None;
                        storage_cut = false;
                        storage_bytes = None;
                        builder_required = false;
                        builder_index = 0;
                        builder_mask = 0;
                        builder_values = [0; 2];
                        require_value_on_success = false;
                        saw_value = false;
                        if let Some(Record::Meta(Part::Task, task)) =
                            capture.records.get(index + 2).copied()
                        {
                            action_kind = Some(task[0]);
                            if task[0] == 0 {
                                let (start, end) = last_snapshot.ok_or(Incomplete::InvalidState)?;
                                let mut context = None;
                                for record in capture
                                    .records
                                    .get(start..end)
                                    .ok_or(Incomplete::InvalidState)?
                                {
                                    work.spend()?;
                                    if let Record::Frame(actual, function, block, statement, _, _) =
                                        *record
                                    {
                                        if actual == frame
                                            && context
                                                .replace((function, block, statement))
                                                .is_some()
                                        {
                                            return Err(Incomplete::InvalidState);
                                        }
                                    }
                                }
                                let (function, block, statement) =
                                    context.ok_or(Incomplete::InvalidState)?;
                                let definition = contract
                                    .executable
                                    .function(function)
                                    .map_err(|_| Incomplete::InvalidState)?;
                                let mut selected_block = None;
                                for (candidate, data) in definition.blocks() {
                                    work.spend()?;
                                    if candidate == block && selected_block.replace(data).is_some()
                                    {
                                        return Err(Incomplete::InvalidState);
                                    }
                                }
                                let selected_block =
                                    selected_block.ok_or(Incomplete::InvalidState)?;
                                if let Some(crate::mir::Statement::Let { local, span, .. }) =
                                    selected_block.statements().get(statement)
                                {
                                    expected_reinitialization =
                                        Some((frame, local.0 as u64, *span));
                                } else if statement > selected_block.statements().len() {
                                    return Err(Incomplete::InvalidState);
                                }
                            }
                            if task[0] == 11 {
                                let Some(Record::Destination(frame, place, field)) =
                                    capture.records.get(index + 3).copied()
                                else {
                                    return Err(Incomplete::InvalidState);
                                };
                                action_destination = Some((frame, place, field));
                            }
                            if task[0] == 10 {
                                action_invoke = Some((task[1], task[2]));
                            }
                            // These actual reached task kinds publish exactly one
                            // ordinary value if they complete successfully. For
                            // expressions bind the original contract ordinal; do
                            // not derive a value from the expected ledger.
                            require_value_on_success = matches!(task[0], 6 | 7 | 9 | 14);
                            if matches!(task[0], 1 | 2) {
                                let Some(Record::Expression(ordinal)) =
                                    capture.records.get(index + 3).copied()
                                else {
                                    return Err(Incomplete::InvalidState);
                                };
                                let mut expression = None;
                                for (candidate, candidate_ordinal) in contract.expressions() {
                                    work.spend()?;
                                    if *candidate_ordinal == ordinal {
                                        if expression.is_some() {
                                            return Err(Incomplete::InvalidState);
                                        }
                                        expression = Some(*candidate);
                                    }
                                }
                                let expression = expression.ok_or(Incomplete::InvalidState)?;
                                expected_read = match &expression.kind {
                                    ExprKind::Parameter(id) => Some((2, 1, id.0 as u64, ABSENT)),
                                    ExprKind::Local(id) => Some((
                                        if matches!(expression.ty, ExprType::Record(_)) {
                                            3
                                        } else {
                                            2
                                        },
                                        2,
                                        id.0 as u64,
                                        ABSENT,
                                    )),
                                    ExprKind::CopyFieldRead {
                                        owner,
                                        record,
                                        field,
                                    } if record.0 == 0 => {
                                        let (kind, id) = match owner {
                                            hir::Place::Parameter(id) => (1, id.0 as u64),
                                            hir::Place::Local(id) => (2, id.0 as u64),
                                        };
                                        Some((11, kind, id, field.0 as u64))
                                    }
                                    _ => None,
                                };
                                if matches!(expected_read, Some((3, ..))) {
                                    require(task[0] == 1)?;
                                    record_move_source = Some(n1_record_move_source(
                                        contract, ordinal, expression, work,
                                    )?);
                                }
                                require_value_on_success = matches!(
                                    &expression.kind,
                                    ExprKind::BoolLiteral(_)
                                        | ExprKind::IntegerLiteral(_)
                                        | ExprKind::FormedRangeLiteral(_)
                                        | ExprKind::Parameter(_)
                                        | ExprKind::Local(_)
                                        | ExprKind::CopyFieldRead { .. }
                                );
                            }
                            if matches!(task[0], 5 | 8) {
                                let Some(Record::Binary(operator)) =
                                    capture.records.get(index + 3).copied()
                                else {
                                    return Err(Incomplete::InvalidState);
                                };
                                let value = top_bool.ok_or(Incomplete::InvalidState)?;
                                if task[0] == 8 {
                                    require(operator == BinaryOp::And)?;
                                    short_left = Some(value);
                                }
                                require_value_on_success = match operator {
                                    BinaryOp::And => !value,
                                    BinaryOp::Or => value,
                                    _ => return Err(Incomplete::InvalidState),
                                };
                            }
                            if task[0] == 9 {
                                let Some(Record::Meta(Part::Initializer, a)) =
                                    capture.records.get(index + 3).copied()
                                else {
                                    return Err(Incomplete::InvalidState);
                                };
                                let Some(Record::Expression(_)) =
                                    capture.records.get(index + 4).copied()
                                else {
                                    return Err(Incomplete::InvalidState);
                                };
                                let Some(Record::Meta(Part::Initializer, b)) =
                                    capture.records.get(index + 5).copied()
                                else {
                                    return Err(Incomplete::InvalidState);
                                };
                                let Some(Record::Expression(_)) =
                                    capture.records.get(index + 6).copied()
                                else {
                                    return Err(Incomplete::InvalidState);
                                };
                                require(
                                    a[1..].iter().all(|x| *x == ABSENT)
                                        && b[1..].iter().all(|x| *x == ABSENT),
                                )?;
                                record_action = Some((frame, task[1], [a[0], b[0]]));
                            }
                        }
                    }
                    Record::Cut(cut, _, frames, origin, expression, terminal) => {
                        require(observed.drain.is_none() && observed.intake.is_none())?;
                        if let Some(source) = &record_move_source {
                            if let Cut::Storage(bytes) = cut {
                                if selected_read_seen {
                                    require(pending_frame.is_some())?;
                                } else {
                                    // The source is still in its local at this zero-byte cut.
                                    // A later publication cut or any other affordable storage
                                    // request cannot authorize the Move.
                                    require(
                                        bytes == 0
                                            && expression_gate_passed
                                            && matches!(
                                                snapshot_cut,
                                                Some(Cut::ExpressionDepth(_))
                                            )
                                            && !terminal
                                            && origin == source.origin.span
                                            && expression == Some(source.site.origin)
                                            && pending_frame.is_none()
                                            && record_move_transition.is_none(),
                                    )?;
                                    record_move_frame_seen = false;
                                }
                            }
                            if cut == Cut::Transition && expression_gate_passed {
                                require(selected_read_seen && record_move_transition.is_none())?;
                            }
                        }
                        if reused_lookup_requires_witness {
                            N1_MISSING_WITNESS_AT_CUT.with(|flag| flag.set(Some(terminal)));
                        }
                        require(!reused_lookup_requires_witness)?;
                        lookup_snapshot = false;
                        if matches!(cut, Cut::Storage(_))
                            && action_kind == Some(0)
                            && expected_reinitialization.is_some()
                            && continuing_drive_seen
                            && !reinitialization_seen
                        {
                            require(!lookup_cut_seen)?;
                            lookup_cut_seen = true;
                            lookup_snapshot = true;
                            lookup_frame_seen = false;
                            lookup_capacity = None;
                            lookup_slot_count = 0;
                            lookup_local_seen = false;
                        }
                        if cut == Cut::Transition {
                            require(executing_task.take().is_some())?;
                        }
                        if cut == Cut::Transition && action_kind == Some(11) && !terminal {
                            require(commit_observed && commit_operand.is_none())?;
                        }
                        if cut == Cut::Transition && action_kind == Some(1) && !terminal {
                            require(
                                selected_read_result.is_none()
                                    && expected_read.is_some() == selected_read_seen,
                            )?;
                        }
                        if cut == Cut::Transition && action_kind == Some(0) && !terminal {
                            require(expected_reinitialization.is_some() == reinitialization_seen)?;
                            if expected_reinitialization.is_some() {
                                require(let_commit_queued)?;
                            }
                        }
                        if cut == Cut::Transition && action_kind == Some(10) && !terminal {
                            let (_, count) = action_invoke.ok_or(Incomplete::InvalidState)?;
                            require(
                                intake_count as u64 == count && intake_truncated == (count != 0),
                            )?;
                        }
                        if cut == Cut::Transition && action_kind == Some(14) && !terminal {
                            require(return_value_pushed && return_frame_retired)?;
                        }
                        if cut == Cut::Transition && action_kind == Some(8) && !terminal {
                            let left = short_left.ok_or(Incomplete::InvalidState)?;
                            require(short_pushes == if left { 1 } else { 0 })?;
                        }
                        if cut == Cut::Transition
                            && root_retired
                            && action_kind == Some(14)
                            && !terminal
                            && frames == 0
                            && queue.is_empty()
                        {
                            require(!root_delivery_ready)?;
                            root_delivery_ready = true;
                        }
                        if cut == Cut::Transition && !terminal && require_value_on_success {
                            require(saw_value)?;
                        }
                        if failed_publication {
                            require(cut == Cut::Transition && terminal)?;
                            failed_publication = false;
                        }
                        if builder_index == 1 {
                            return Err(Incomplete::InvalidState);
                        }
                        if builder_required {
                            require(builder_index == 2)?;
                        }
                        if pending_frame.is_some() {
                            require(!pending_cut_seen && matches!(cut, Cut::Storage(_)))?;
                            pending_cut_seen = true;
                        }
                        in_snapshot = true;
                        snapshot_start = Some(index);
                        snapshot_queue_index = 0;
                        snapshot_origin_seen = false;
                        snapshot_frame = None;
                        snapshot_function = None;
                        snapshot_slot_count = 0;
                        snapshot_operand_count = 0;
                        snapshot_cut = Some(cut);
                        snapshot_terminal = terminal;
                        last_operand_index = None;
                        storage_cut = matches!(cut, Cut::Storage(_));
                        last_storage_affordable = None;
                        storage_bytes = match cut {
                            Cut::Storage(bytes) => Some(bytes),
                            _ => None,
                        };
                        tail = [None, None];
                        tail_indices = [None, None];
                        top_bool = None;
                    }
                    Record::Frame(frame, function, block, statement, ..) if in_snapshot => {
                        if let Some(source) = &record_move_source {
                            if storage_cut && !selected_read_seen && action_frame == Some(frame) {
                                require(
                                    !record_move_frame_seen
                                        && (function, block, statement)
                                            == (
                                                source.site.function,
                                                source.site.block,
                                                source.cursor,
                                            ),
                                )?;
                                record_move_frame_seen = true;
                            }
                        }
                        if lookup_snapshot
                            && expected_reinitialization
                                .is_some_and(|(target, _, _)| target == frame)
                        {
                            require(!lookup_frame_seen)?;
                            lookup_frame_seen = true;
                        }
                        snapshot_frame = Some(frame);
                        snapshot_function = Some(function.0 as u64);
                    }
                    Record::FrameStorage(capacity) if in_snapshot && lookup_snapshot => {
                        let (target, _, _) =
                            expected_reinitialization.ok_or(Incomplete::InvalidState)?;
                        if snapshot_frame == Some(target) {
                            require(
                                lookup_frame_seen && lookup_capacity.replace(capacity).is_none(),
                            )?;
                        }
                    }
                    Record::OriginKind(kind)
                        if in_snapshot && storage_cut && !selected_read_seen =>
                    {
                        if let Some(source) = &record_move_source {
                            require(kind == source.origin.kind)?;
                        }
                    }
                    Record::Slot(place, state) if in_snapshot => {
                        let frame = snapshot_frame.ok_or(Incomplete::InvalidState)?;
                        let (kind, id) = match place {
                            hir::Place::Parameter(id) => (1, id.0 as u64),
                            hir::Place::Local(id) => (2, id.0 as u64),
                        };
                        let mut selected = None;
                        for slot in &observed.slots {
                            work.spend()?;
                            if slot.frame == frame && slot.kind == kind && slot.place == id {
                                if selected.replace(slot).is_some() {
                                    return Err(Incomplete::InvalidState);
                                }
                            }
                        }
                        let slot = selected.ok_or(Incomplete::InvalidState)?;
                        if lookup_snapshot {
                            let (target, local, _) =
                                expected_reinitialization.ok_or(Incomplete::InvalidState)?;
                            if frame == target {
                                require(lookup_capacity.is_some())?;
                                lookup_slot_count =
                                    lookup_slot_count.checked_add(1).ok_or(Incomplete::Work)?;
                                if kind == 2 && id == local {
                                    require(!lookup_local_seen)?;
                                    lookup_local_seen = true;
                                }
                            }
                        }
                        require(slot.state == u64::from(state))?;
                        if state == 1 {
                            for _ in 0..6 {
                                work.spend()?;
                            }
                            require(n1_image_matches_value(
                                slot.image,
                                &capture.records,
                                index + 1,
                            ))?;
                        }
                        snapshot_slot_count =
                            snapshot_slot_count.checked_add(1).ok_or(Incomplete::Work)?;
                    }
                    Record::Operand if in_snapshot => {
                        let image = *observed
                            .operands
                            .get(snapshot_operand_count)
                            .ok_or(Incomplete::InvalidState)?;
                        for _ in 0..6 {
                            work.spend()?;
                        }
                        require(n1_image_matches_value(image, &capture.records, index + 1))?;
                        snapshot_operand_count = snapshot_operand_count
                            .checked_add(1)
                            .ok_or(Incomplete::Work)?;
                        last_operand_index = Some(index);
                        tail[0] = tail[1];
                        tail_indices[0] = tail_indices[1];
                        tail_indices[1] = Some(index);
                        tail[1] = match capture.records.get(index + 1) {
                            Some(Record::Range(ty, value)) => Some((ty.0 as u64, *value as u64)),
                            _ => None,
                        };
                        top_bool = match capture.records.get(index + 1) {
                            Some(Record::Bool(value)) => Some(*value),
                            _ => None,
                        };
                    }
                    Record::Inventory(_, _, _, tasks, _) if in_snapshot => {
                        require(tasks == queue.len())?;
                    }
                    Record::Continuation(_) if in_snapshot => {
                        require(snapshot_origin_seen)?;
                        snapshot_origin_seen = false;
                        let (_, start, end) = *queue
                            .get(snapshot_queue_index)
                            .ok_or(Incomplete::InvalidState)?;
                        let length = end.checked_sub(start).ok_or(Incomplete::Work)?;
                        let actual_end = index.checked_add(length).ok_or(Incomplete::Work)?;
                        let actual = capture
                            .records
                            .get(index..actual_end)
                            .ok_or(Incomplete::InvalidState)?;
                        let pushed = capture
                            .records
                            .get(start..end)
                            .ok_or(Incomplete::InvalidState)?;
                        for (expected, actual) in pushed.iter().zip(actual) {
                            work.spend()?;
                            require(expected == actual)?;
                        }
                        snapshot_queue_index = snapshot_queue_index
                            .checked_add(1)
                            .ok_or(Incomplete::Work)?;
                    }
                    Record::Accounting(execution, Some(storage)) if in_snapshot => {
                        require(!snapshot_origin_seen && snapshot_queue_index == queue.len())?;
                        require(
                            snapshot_slot_count == observed.slots.len()
                                && snapshot_operand_count == observed.operands.len(),
                        )?;
                        last_snapshot = Some((
                            snapshot_start.take().ok_or(Incomplete::InvalidState)?,
                            index,
                        ));
                        if let Some(Cut::ExpressionDepth(depth)) = snapshot_cut {
                            if action_kind == Some(1) && depth <= execution.expression_depth {
                                expression_gate_passed = true;
                            }
                        }
                        if let Some(bytes) = storage_bytes {
                            last_storage_affordable = Some(
                                storage
                                    .checked_add(bytes)
                                    .is_some_and(|wanted| wanted <= execution.working_storage),
                            );
                            if record_move_source.is_some() && !selected_read_seen {
                                require(
                                    record_move_frame_seen && last_storage_affordable == Some(true),
                                )?;
                                // Accounting is followed by the buffer census and snapshot end.
                                // The typed Move must immediately follow that whole snapshot.
                                record_move_transition =
                                    Some(index.checked_add(3).ok_or(Incomplete::Work)?);
                            }
                            if lookup_snapshot {
                                let capacity = lookup_capacity.ok_or(Incomplete::InvalidState)?;
                                let (target, _, _) =
                                    expected_reinitialization.ok_or(Incomplete::InvalidState)?;
                                let mut reference_capacity = 0usize;
                                for slot in &observed.slots {
                                    work.spend()?;
                                    if slot.frame == target {
                                        reference_capacity = reference_capacity
                                            .checked_add(1)
                                            .ok_or(Incomplete::Work)?;
                                    }
                                }
                                // FC6 fixes the N1 reference trace: the initial
                                // parameter slots use their count as capacity,
                                // and each full exact growth adds one. This is
                                // not a general allocator capacity guarantee;
                                // native entry still requires the geometry probe.
                                require(
                                    lookup_frame_seen
                                        && lookup_slot_count == reference_capacity
                                        && capacity == reference_capacity,
                                )?;
                                let expected = if lookup_local_seen {
                                    0
                                } else {
                                    contract.schedule().machine[3]
                                };
                                // Derive the request from the selected frame's
                                // transition ledger and the approved schedule.
                                for _ in 0..3 {
                                    work.spend()?;
                                }
                                require(bytes == expected)?;
                                if lookup_local_seen && last_storage_affordable == Some(true) {
                                    reused_lookup_requires_witness = true;
                                }
                            }
                        }
                        if snapshot_cut == Some(Cut::Transition) {
                            if let Some(published) = published_words.take() {
                                require(!snapshot_terminal)?;
                                let operand = last_operand_index.ok_or(Incomplete::InvalidState)?;
                                // Charge bounded lookahead against the comparison budget.
                                for _ in 0..7 {
                                    work.spend()?;
                                }
                                require(n1_value_matches_operand(
                                    published,
                                    &capture.records,
                                    operand,
                                ))?;
                            }
                        }
                        if pending_frame.is_some() && pending_cut_seen {
                            let bytes = storage_bytes.ok_or(Incomplete::InvalidState)?;
                            pending_affordable = Some(
                                storage
                                    .checked_add(bytes)
                                    .is_some_and(|wanted| wanted <= execution.working_storage),
                            );
                        }
                        if record_action.is_some() && builder_index == 0 {
                            if let Some(bytes) = storage_bytes {
                                builder_required = storage
                                    .checked_add(bytes)
                                    .is_some_and(|wanted| wanted <= execution.working_storage);
                                record_cut_index = snapshot_start
                                    .or_else(|| last_snapshot.map(|snapshot| snapshot.0));
                            }
                        }
                        in_snapshot = false;
                    }
                    Record::Accounting(_, None) if in_snapshot => {
                        return Err(Incomplete::InvalidState)
                    }
                    Record::Delivered => {
                        require(root_delivery_seen)?;
                        let image = root_delivery_image.take().ok_or(Incomplete::InvalidState)?;
                        for _ in 0..6 {
                            work.spend()?;
                        }
                        require(n1_image_matches_value(image, &capture.records, index + 1))?;
                    }
                    _ => (),
                }
                predecessor.push(other);
            }
        }
    }
    work.0 = work
        .0
        .checked_sub(constructor_witnesses.len())
        .ok_or(Incomplete::Work)?;
    require(record_move_transition.is_none())?;
    require(
        skip_queue_until.is_none()
            && selected_origin.is_none()
            && executing_task.is_none()
            && root_delivery_image.is_none()
            && !failed_publication
            && !reused_lookup_requires_witness
            && published_words.is_none()
            && pending_frame.is_none()
            && record_removal_index.is_none()
            && builder_index != 1
            && (!builder_required || builder_index == 2)
            && indices.len() == count
            && constructor_witnesses.len() == builders
            && constructor_witnesses.iter().all(|w| w.pending.is_some()),
    )?;
    Ok(Some(N1PredecessorProjection {
        predecessor,
        indices,
        constructor_witnesses,
    }))
}

/// Validate one retained interpreter session without starting or advancing it.
/// Approval is checked against an independently retained contract. The caller
/// must still bind its own invocation nonce and perform the N1 projection.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn validate_single<'s, 'e>(
    session: &'s Session<'e>,
    expected: &contract::Contract<'e>,
    limits: ComparisonLimits,
) -> Result<LocallyValidatedSession<'s, 'e>, Incomplete> {
    if !session.contract.same_approval(expected) || session.entry != expected.entry() {
        return Err(Incomplete::Authority);
    }
    // Match the predecessor comparator's bounded admission before spending
    // authority work or allocating projection scratch.
    if limits.records == 0
        || limits.records > 1_048_576
        || limits.nodes == 0
        || limits.nodes > 1_048_576
        || limits.work == 0
        || limits.work > 100_000_000
        || limits.storage > 268_435_456
    {
        return Err(Incomplete::Admission);
    }
    let mut work = Work(limits.work);
    let control = session
        .machine()
        .control
        .try_borrow()
        .map_err(|_| Incomplete::UncoveredState)?;
    if let Some(control) = control.as_ref() {
        work.0 = work
            .0
            .checked_sub(control.input_work())
            .ok_or(Incomplete::Work)?;
    }
    let authority = session
        .authority
        .as_ref()
        .ok_or(Incomplete::UncoveredState)?;
    let authority_work = authority
        .comparison_work()
        .checked_mul(2)
        .ok_or(Incomplete::Work)?;
    work.0 = work.0.checked_sub(authority_work).ok_or(Incomplete::Work)?;
    if !authority.equivalent(authority)? {
        return Err(Incomplete::InvalidState);
    }
    let held = session
        .machine()
        .observation
        .try_borrow()
        .map_err(|_| Incomplete::UncoveredState)?;
    let capture = std::cell::Ref::filter_map(held, |observation| observation.as_ref())
        .map_err(|_| Incomplete::UncoveredState)?;
    // Preserve the capture's first failure before inspecting any projection.
    if let Some(reason) = capture.incomplete {
        return Err(reason);
    }
    if !capture.finished {
        return Err(Incomplete::Pending);
    }
    protection(
        Protection::Seal,
        capture.sealed_count == Some(capture.records.len()),
    )?;
    if capture.records.len() > limits.records {
        return Err(Incomplete::Records);
    }
    #[cfg(test)]
    let projection = n1_predecessor_projection(&capture, session.contract, limits, &mut work)?;
    #[cfg(test)]
    let mut scratch_limits = limits;
    #[cfg(test)]
    if let Some(ref projection) = projection {
        let bytes = projection
            .predecessor
            .capacity()
            .checked_mul(size_of::<Record>())
            .and_then(|n| {
                projection
                    .indices
                    .capacity()
                    .checked_mul(size_of::<usize>())
                    .and_then(|m| n.checked_add(m))
            })
            .and_then(|n| {
                projection
                    .constructor_witnesses
                    .capacity()
                    .checked_mul(size_of::<N1ConstructorWitnessIndex>())
                    .and_then(|m| n.checked_add(m))
            })
            .ok_or(Incomplete::Work)?;
        scratch_limits.storage = scratch_limits
            .storage
            .checked_sub(bytes)
            .ok_or(Incomplete::UncoveredState)?;
    }
    #[cfg(test)]
    let mut scratch = Scratch::new(scratch_limits, session.contract.schedule())?;
    #[cfg(not(test))]
    let mut scratch = Scratch::new(limits, session.contract.schedule())?;
    #[cfg(test)]
    if let Some(ref projection) = projection {
        if let Some(reason) = capture.incomplete {
            return Err(reason);
        }
        if !capture.finished {
            return Err(Incomplete::Pending);
        }
        protection(
            Protection::Seal,
            capture.sealed_count == Some(capture.records.len()),
        )?;
        if capture.records.len() > limits.records {
            return Err(Incomplete::Records);
        }
        validate_records(
            session.contract,
            &capture,
            &projection.predecessor,
            &mut scratch,
            &mut work,
            session.machine().limits,
            session.primary(),
            control.as_ref(),
        )?;
    } else {
        validate_one(
            session,
            &capture,
            &mut scratch,
            &mut work,
            limits,
            control.as_ref(),
        )?;
    }
    #[cfg(not(test))]
    validate_one(
        session,
        &capture,
        &mut scratch,
        &mut work,
        limits,
        control.as_ref(),
    )?;
    #[cfg(test)]
    let retained_storage = projection
        .as_ref()
        .map_or(Some(0), |value| {
            value
                .indices
                .capacity()
                .checked_mul(size_of::<usize>())
                .and_then(|n| {
                    value
                        .constructor_witnesses
                        .capacity()
                        .checked_mul(size_of::<N1ConstructorWitnessIndex>())
                        .and_then(|m| n.checked_add(m))
                })
        })
        .ok_or(Incomplete::Work)?;
    #[cfg(test)]
    let validation_work = limits.work.checked_sub(work.0).ok_or(Incomplete::Work)?;
    #[cfg(test)]
    let (n1_indices, n1_constructor_witnesses) = projection.map_or_else(
        || (Vec::new(), Vec::new()),
        |p| (p.indices, p.constructor_witnesses),
    );
    Ok(LocallyValidatedSession {
        session,
        capture,
        #[cfg(test)]
        n1_indices,
        #[cfg(test)]
        n1_constructor_witnesses,
        #[cfg(test)]
        n1_validation_work: validation_work,
        #[cfg(test)]
        n1_retained_storage: retained_storage,
    })
}

fn compare_inner(a: &Session<'_>, b: &Session<'_>, limits: ComparisonLimits) -> Valid<Comparison> {
    if !a.contract.same_approval(b.contract) || a.entry != b.entry {
        return Err(Incomplete::Authority);
    }
    let mut common_a = a.machine().limits;
    let mut common_b = b.machine().limits;
    common_a.rendered_output = 1;
    common_b.rendered_output = 1;
    if common_a != common_b {
        return Err(Incomplete::Admission);
    }
    let mut scratch = Scratch::new(limits, a.contract.schedule())?;
    let mut work = Work(limits.work);
    let control_a = a.machine().control.borrow();
    let control_b = b.machine().control.borrow();
    match (control_a.as_ref(), control_b.as_ref()) {
        (None, None) => (),
        (Some(left), Some(right)) => {
            let amount = left
                .input_work()
                .checked_add(right.input_work())
                .ok_or(Incomplete::Work)?;
            work.0 = work.0.checked_sub(amount).ok_or(Incomplete::Work)?;
            if !left.same_input(right) {
                return Err(Incomplete::Admission);
            }
        }
        _ => return Err(Incomplete::Admission),
    }

    let (Some(authority_a), Some(authority_b)) = (&a.authority, &b.authority) else {
        return Err(Incomplete::UncoveredState);
    };
    let amount = authority_a
        .comparison_work()
        .checked_add(authority_b.comparison_work())
        .ok_or(Incomplete::Work)?;
    work.0 = work.0.checked_sub(amount).ok_or(Incomplete::Work)?;
    if !authority_a.equivalent(authority_b)? {
        return Err(Incomplete::InvalidState);
    }
    let left = a.capture();
    let right = b.capture();
    for capture in [&*left, &*right] {
        if let Some(reason) = capture.incomplete {
            return Err(reason);
        }
        if !capture.finished {
            return Err(Incomplete::Pending);
        }
        protection(
            Protection::Seal,
            capture.sealed_count == Some(capture.records.len()),
        )?;
        if capture.records.len() > limits.records {
            return Err(Incomplete::Records);
        }
    }
    validate(
        a.contract,
        &left,
        &mut scratch,
        &mut work,
        a.machine().limits,
        a.primary(),
        control_a.as_ref(),
    )?;
    validate(
        b.contract,
        &right,
        &mut scratch,
        &mut work,
        b.machine().limits,
        b.primary(),
        control_b.as_ref(),
    )?;
    correspondence(&left.records, &right.records, &mut scratch, &mut work)
}

fn meta_kind(part: Part, d: [u64; 8], index: usize) -> Option<Kind> {
    use Kind::*;
    match (part, index) {
        (Part::ResultHandle, 0)
        | (Part::ResultCell, 0)
        | (Part::ResultCell, 6)
        | (Part::ResultMatch, 1)
        | (Part::CompletionOutcome, 0)
        | (Part::ResultTicket, 0) => Some(Result),
        (Part::ResultCell, 3) if d[2] == 2 => Some(Production),
        (Part::ResultTicket, 2) if d[1] == 2 => Some(Production),
        (Part::TemporaryHandle, 0)
        | (Part::TemporaryActivation, 0)
        | (Part::TemporaryActivation, 4)
        | (Part::TemporaryOwner, 0)
        | (Part::PendingRecord, 4)
        | (Part::PendingRecord, 6)
        | (Part::InertRecord, 5)
        | (Part::InertRecord, 7)
        | (Part::Buffers, 4)
        | (Part::Completion, 3) => Some(Temporary),
        (Part::SensorHandle, 1)
        | (Part::Token, 1)
        | (Part::Production, 6)
        | (Part::Completion, 5) => Some(Sensor),
        (Part::Leaf, 2) => Some(Leaf),
        (Part::ResultMatch, 0)
        | (Part::ResultMatchFrame, 0)
        | (Part::TemporaryActivation, 1)
        | (Part::ResourceFrame, 0)
        | (Part::Scope, 0)
        | (Part::GenerationSlot, 0)
        | (Part::PendingRecord, 1)
        | (Part::Replacement, 1)
        | (Part::InertRecord, 1)
        | (Part::Buffers, 3)
        | (Part::Completion, 0) => Some(Frame),
        (Part::Scope, 2) | (Part::Generation, 0) | (Part::Replacement, 6) => Some(Scope),
        (Part::Generation, 2) | (Part::GenerationSlot, 2) | (Part::Replacement, 7) => {
            Some(Generation)
        }
        (Part::PendingRecord, 0) => Some(Pending),
        (Part::Replacement, 0) => Some(Replacement),
        (Part::InertRecord, 0) => Some(Staging),
        (Part::TrustedState, 0) | (Part::Token, 0) | (Part::Production, 1) => Some(Realm),
        (Part::Receipt | Part::PendingReceipt, 0)
        | (Part::Production, 4)
        | (Part::Completion, 1) => Some(Invocation),
        (Part::Production, 0) => Some(Production),
        (Part::Production, 2) => Some(Result),
        (Part::Task, 1) => match d[0] {
            3 | 4 => Some(Temporary),
            12 => Some(Replacement),
            16 | 17 => Some(Pending),
            18 | 19 => Some(Staging),
            20 => Some(Result),
            _ => None,
        },
        (Part::Task, 2) if matches!(d[0], 2 | 5) => Some(Temporary),
        (Part::Task, 3) if d[0] == 22 => Some(Temporary),
        _ => None,
    }
}
fn pair_optional(
    s: &mut Scratch,
    w: &mut Work,
    kind: Kind,
    a: u64,
    b: u64,
    stamp: usize,
) -> Valid<bool> {
    if a == ABSENT || b == ABSENT {
        Ok(a == b)
    } else {
        s.pair(key(kind, a), key(kind, b), stamp, w)
    }
}
fn equal_record(a: Record, b: Record, s: &mut Scratch, w: &mut Work, stamp: usize) -> Valid<bool> {
    match (a, b) {
        (Record::Frame(x, f, block, at, p, origin), Record::Frame(y, g, other, to, q, source)) => {
            if f != g || block != other || at != to || origin != source {
                return Ok(false);
            }
            Ok(s.pair(key(Kind::Frame, x), key(Kind::Frame, y), stamp, w)?
                && pair_optional(
                    s,
                    w,
                    Kind::Frame,
                    p.unwrap_or(ABSENT),
                    q.unwrap_or(ABSENT),
                    stamp,
                )?)
        }
        (Record::Reference(k, t, x, p), Record::Reference(l, u, y, q)) => {
            if k != l || t != u || p != q {
                return Ok(false);
            }
            s.pair(key(Kind::Frame, x), key(Kind::Frame, y), stamp, w)
        }
        (Record::Continuation(x), Record::Continuation(y)) => {
            s.pair(key(Kind::Frame, x), key(Kind::Frame, y), stamp, w)
        }
        (Record::Publication(x, a), Record::Publication(y, b))
        | (Record::Transit(x, a), Record::Transit(y, b)) => {
            if a != b {
                return Ok(false);
            }
            s.pair(
                key(Kind::Result, x as u64),
                key(Kind::Result, y as u64),
                stamp,
                w,
            )
        }
        (Record::Destination(x, p, f), Record::Destination(y, q, g)) => {
            if p != q || f != g {
                return Ok(false);
            }
            s.pair(key(Kind::Frame, x), key(Kind::Frame, y), stamp, w)
        }
        (Record::TemporaryBegin(x, f, r, p), Record::TemporaryBegin(y, g, t, q)) => {
            if r != t {
                return Ok(false);
            }
            Ok(
                s.pair(key(Kind::Temporary, x), key(Kind::Temporary, y), stamp, w)?
                    && s.pair(key(Kind::Frame, f), key(Kind::Frame, g), stamp, w)?
                    && pair_optional(
                        s,
                        w,
                        Kind::Temporary,
                        p.unwrap_or(ABSENT),
                        q.unwrap_or(ABSENT),
                        stamp,
                    )?,
            )
        }
        (Record::TemporaryRegister(x, i, site), Record::TemporaryRegister(y, j, other)) => {
            if site != other {
                return Ok(false);
            }
            Ok(
                s.pair(key(Kind::Temporary, x), key(Kind::Temporary, y), stamp, w)?
                    && s.pair(
                        Key(Kind::Owner, x, i as u64),
                        Key(Kind::Owner, y, j as u64),
                        stamp,
                        w,
                    )?,
            )
        }
        (Record::TemporaryTransfer(x, i, at), Record::TemporaryTransfer(y, j, to)) => {
            if at != to {
                return Ok(false);
            }
            Ok(
                s.pair(key(Kind::Temporary, x), key(Kind::Temporary, y), stamp, w)?
                    && s.pair(
                        Key(Kind::Owner, x, i as u64),
                        Key(Kind::Owner, y, j as u64),
                        stamp,
                        w,
                    )?,
            )
        }
        (Record::TemporaryCleanup(x, i), Record::TemporaryCleanup(y, j)) => {
            Ok(
                s.pair(key(Kind::Temporary, x), key(Kind::Temporary, y), stamp, w)?
                    && s.pair(
                        Key(Kind::Owner, x, i as u64),
                        Key(Kind::Owner, y, j as u64),
                        stamp,
                        w,
                    )?,
            )
        }
        (Record::TemporaryRetire(x), Record::TemporaryRetire(y)) => {
            s.pair(key(Kind::Temporary, x), key(Kind::Temporary, y), stamp, w)
        }
        (
            Record::LogicalActivation(id, frame, function, parent, span, occurrence),
            Record::LogicalActivation(other, raw, target, ancestor, origin, count),
        ) => Ok(id == other
            && function == target
            && parent == ancestor
            && span == origin
            && occurrence == count
            && s.pair(key(Kind::Frame, frame), key(Kind::Frame, raw), stamp, w)?),
        (Record::Releasing(address, kind, raw), Record::Releasing(other, tag, value)) => {
            let k = if kind == 0 { Kind::Leaf } else { Kind::Sensor };
            Ok(address == other && kind == tag && s.pair(key(k, raw), key(k, value), stamp, w)?)
        }
        (Record::CleanupLeaf(x, finished), Record::CleanupLeaf(y, other)) => {
            Ok(finished == other && s.pair(key(Kind::Leaf, x), key(Kind::Leaf, y), stamp, w)?)
        }
        (Record::ResourceEvent(kind, x), Record::ResourceEvent(other, y)) => {
            if kind != other {
                return Ok(false);
            }
            let k = if kind == 4 { Kind::Frame } else { Kind::Leaf };
            s.pair(key(k, x), key(k, y), stamp, w)
        }
        (Record::TrustedEvent(x), Record::TrustedEvent(y)) => {
            use trusted::Event::*;
            let (kind, a, b, static_equal) = match (x, y) {
                (Attempt(a, op), Attempt(b, other)) => (Kind::Invocation, a, b, op == other),
                (Received(a, tag), Received(b, other)) => (Kind::Invocation, a, b, tag == other),
                (Published(a, tag), Published(b, other))
                | (FinishProtected(a, tag), FinishProtected(b, other)) => {
                    (Kind::Invocation, a, b, tag == other)
                }
                (FinishPrefix(a, prefix), FinishPrefix(b, other)) => {
                    (Kind::Invocation, a, b, prefix == other)
                }
                (ReleaseAttempt(a, op), ReleaseAttempt(b, other)) => {
                    (Kind::Sensor, a, b, op == other)
                }
                (ReleaseComplete(a), ReleaseComplete(b))
                | (ReleaseFailure(a), ReleaseFailure(b)) => (Kind::Sensor, a, b, true),
                _ => return Ok(false),
            };
            if !static_equal {
                return Ok(false);
            }
            s.pair(key(kind, a), key(kind, b), stamp, w)
        }
        (Record::Meta(part, x), Record::Meta(other, y)) => {
            if part != other {
                return Ok(false);
            }
            for index in 0..8 {
                w.spend()?;
                let owner = match (part, index) {
                    (Part::TemporaryHandle | Part::TemporaryOwner, 1) => {
                        Some((x[0], x[1], y[0], y[1]))
                    }
                    (Part::Completion, 4) => Some((x[3], x[4], y[3], y[4])),
                    _ => None,
                };
                if let Some((a, i, b, j)) = owner {
                    if !s.pair(Key(Kind::Owner, a, i), Key(Kind::Owner, b, j), stamp, w)? {
                        return Ok(false);
                    }
                } else if let Some(kind) = meta_kind(part, x, index) {
                    if meta_kind(part, y, index) != Some(kind)
                        || !pair_optional(s, w, kind, x[index], y[index], stamp)?
                    {
                        return Ok(false);
                    }
                } else if x[index] != y[index] {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        (Record::Accounting(mut x, storage), Record::Accounting(mut y, other)) => {
            // Presentation allowance is not a common logical execution counter.
            x.rendered_output = 1;
            y.rendered_output = 1;
            Ok(x == y && storage == other)
        }
        _ => Ok(a == b),
    }
}
fn correspondence(
    a: &[Record],
    b: &[Record],
    scratch: &mut Scratch,
    work: &mut Work,
) -> Valid<Comparison> {
    scratch.pairs.clear();
    let mut stamp = 0;
    for (index, (x, y)) in a.iter().copied().zip(b.iter().copied()).enumerate() {
        work.spend()?;
        if let Record::Inventory(ordinal, ..) = x {
            stamp = ordinal;
        }
        if !equal_record(x, y, scratch, work, stamp)? {
            return Ok(Comparison::Different { record: index });
        }
    }
    if a.len() != b.len() {
        Ok(Comparison::Different {
            record: a.len().min(b.len()),
        })
    } else {
        Ok(Comparison::Equal)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run<'a>(contract: &'a contract::Contract<'a>) -> Session<'a> {
        let mut session = Session::new(
            contract,
            ExecutionLimits::default(),
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        session.advance().unwrap();
        session
    }
    #[test]
    fn ordinary_complete_evidence_compares_equal() {
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let c =
            contract::Contract::extract(&e, e.entry("demo").unwrap(), contract::Limits::default())
                .unwrap();
        let a = run(&c);
        let b = run(&c);
        assert_eq!(
            compare(&a, &b, ComparisonLimits::default()),
            Comparison::Equal
        );
    }
    #[test]
    fn single_session_validation_requires_a_complete_sealed_capture() {
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let c =
            contract::Contract::extract(&e, e.entry("demo").unwrap(), contract::Limits::default())
                .unwrap();
        let pending = Session::new(&c, ExecutionLimits::default(), Limits::default()).unwrap();
        assert!(matches!(
            validate_single(&pending, &c, ComparisonLimits::default()),
            Err(Incomplete::Pending)
        ));
        let complete = run(&c);
        let checked = validate_single(&complete, &c, ComparisonLimits::default()).unwrap();
        assert!(std::ptr::eq(checked.session, &complete));
        assert!(!checked.capture.records.is_empty());
        drop(checked);
        complete
            .machine()
            .observation
            .borrow_mut()
            .as_mut()
            .unwrap()
            .sealed_count = Some(0);
        assert!(matches!(
            validate_single(&complete, &c, ComparisonLimits::default()),
            Err(Incomplete::InvalidState)
        ));
    }

    #[test]
    fn local_trap_validation_is_independent_of_a_changed_or_removed_peer() {
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("trap").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let observation = Limits {
            records: 262_144,
            work: 10_000_000,
            storage: 67_108_864,
            lineage: 128,
        };
        let mut fixed = Session::new(&contract, ExecutionLimits::default(), observation).unwrap();
        assert!(fixed.advance().is_err());
        assert!(validate_single(&fixed, &contract, ComparisonLimits::default()).is_ok());

        let mut peer = Session::new(&contract, ExecutionLimits::default(), observation).unwrap();
        assert!(peer.advance().is_err());
        assert!(validate_single(&peer, &contract, ComparisonLimits::default()).is_ok());
        {
            let mut observation = peer.machine().observation.borrow_mut();
            let capture = observation.as_mut().unwrap();
            let mut changed = false;
            for record in &mut capture.records {
                if let Record::Trap(_, _, _, value) = record {
                    *value = 1003;
                    changed = true;
                }
            }
            assert!(changed);
        }
        // A peer whose capture contradicts its own primary is invalid; its
        // change or removal must not alter the fixed invocation's validity.
        assert!(matches!(
            validate_single(&peer, &contract, ComparisonLimits::default()),
            Err(Incomplete::InvalidState)
        ));
        assert!(validate_single(&fixed, &contract, ComparisonLimits::default()).is_ok());
        drop(peer);
        assert!(validate_single(&fixed, &contract, ComparisonLimits::default()).is_ok());
    }

    #[test]
    #[allow(unused_mut)]
    fn n1_extra_rows_remain_bound_to_the_actual_capture_and_are_not_a_view() {
        use crate::execution::native::carrier::NonceIssuer;
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let c =
            contract::Contract::extract(&e, e.entry("demo").unwrap(), contract::Limits::default())
                .unwrap();
        let mut issuer = NonceIssuer::new(1).unwrap();
        let guard = super::super::n1::SyntheticCaptureGuard::arm_synthetic(
            issuer.issue_synthetic().unwrap(),
            ComparisonLimits::default().work,
        )
        .unwrap();
        let session = run(&c);
        let checked = validate_single(&session, &c, ComparisonLimits::default()).unwrap();
        assert!(checked.n1_indices.len() >= 2);
        assert_eq!(checked.n1_indices[0], 0);
        drop(checked);
        // A too-small budget rejects the local projection rather than growing
        // unaccounted scratch or treating the result as a semantic mismatch.
        let small = ComparisonLimits {
            storage: 0,
            ..ComparisonLimits::default()
        };
        assert!(matches!(
            validate_single(&session, &c, small),
            Err(Incomplete::UncoveredState)
        ));
        let mut capture = session.machine().observation.borrow_mut();
        let row = capture
            .as_mut()
            .unwrap()
            .records
            .iter_mut()
            .find(|r| matches!(r, Record::Meta(Part::N1Pending, _)))
            .unwrap();
        let Record::Meta(_, words) = row else {
            unreachable!()
        };
        words[4] = 2; // Not a valid Bool payload.
        drop(capture);
        assert!(matches!(
            validate_single(&session, &c, ComparisonLimits::default()),
            Err(Incomplete::InvalidState)
        ));
        drop(guard);
    }

    #[test]
    #[allow(clippy::drop_non_drop)]
    fn n1_partial_trap_projection_uses_only_the_same_sessions_primary() {
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("trap").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let expected_nonce = issued.value();
        let guard = super::super::n1::SyntheticCaptureGuard::arm_synthetic(
            issued,
            ComparisonLimits::default().work,
        )
        .unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits::default(),
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        assert!(session.advance().is_err());
        let bound = guard
            .validate(
                &session,
                &contract,
                expected_nonce,
                ComparisonLimits::default(),
            )
            .unwrap();
        assert_eq!(bound.observed_primary().unwrap().tag(), 3);
        let activations = bound
            .project_activations(16, 10_000_000, 67_108_864)
            .unwrap();
        let rows = activations.rows();
        assert_eq!(rows.len(), 3);
        assert_eq!(
            (
                rows[0].raw_frame,
                rows[0].activation,
                rows[0].function,
                rows[0].parent_frame
            ),
            (0, 1, FunctionId(3), None)
        );
        assert_eq!(
            (
                rows[1].raw_frame,
                rows[1].activation,
                rows[1].function,
                rows[1].parent_frame
            ),
            (1, 2, FunctionId(0), Some(0))
        );
        assert_eq!(
            (
                rows[2].raw_frame,
                rows[2].activation,
                rows[2].function,
                rows[2].parent_frame
            ),
            (2, 3, FunctionId(1), Some(0))
        );
        let final_slots = bound
            .project_final_slots(128, 10_000_000, 67_108_864)
            .unwrap();
        assert!(final_slots.rows().iter().any(|slot| matches!(
            slot.value,
            super::super::n1::FinalSlotValue::Range(hir::RangeTypeId(0), 999)
        )));
        assert!(matches!(
            bound.project_final_slots(128, 1, 67_108_864),
            Err(Incomplete::Work)
        ));
        let trap = bound.observed_trap(10_000_000).unwrap();
        assert_eq!(trap.actual(), Some((hir::RangeTypeId(0), 0, 1000, 1002)));
        assert!(matches!(
            &trap.error().kind,
            ErrorKind::RangeTrap { computed: 1002, .. }
        ));
        let terminal = bound
            .project_terminal(262_144, 10_000_000, 67_108_864)
            .unwrap();
        assert_eq!(terminal.primary_tag, 3);
        assert!(terminal.failed_cut.is_none());
        assert!(terminal.final_cut.terminal);
        let final_frame = terminal.final_frame.unwrap();
        assert_eq!(
            (
                final_frame.raw_frame,
                final_frame.function,
                final_frame.block,
                final_frame.parent_frame
            ),
            (2, FunctionId(1), crate::mir::BasicBlockId(0), Some(0))
        );
        let tasks = bound.project_tasks(4096, 10_000_000, 67_108_864).unwrap();
        let binary = tasks.rows().last().unwrap();
        assert!(matches!(
            binary.kind,
            super::super::n1::ObservedTaskKind::Binary {
                operation: BinaryOp::Subtract,
                ..
            }
        ));
        assert_eq!(
            binary.top_operands,
            [
                Some(super::super::n1::ObservedOperand::Range(
                    hir::RangeTypeId(0),
                    999
                )),
                Some(super::super::n1::ObservedOperand::Raw(-3)),
            ]
        );
        // This token checks only the actual local trap fragment. It cannot
        // construct an N1 view or stand in for event/producer validation.
        drop(trap);
        drop(bound);
        {
            let mut observation = session.machine().observation.borrow_mut();
            let capture = observation.as_mut().unwrap();
            let mut changed = false;
            for record in &mut capture.records {
                if let Record::Trap(_, _, _, value) = record {
                    *value = 1003;
                    changed = true;
                }
            }
            assert!(changed);
        }
        // The same session's unchanged primary is authoritative: substituting
        // its captured trap cannot be repaired by consulting a peer.
        assert!(matches!(
            guard.validate(
                &session,
                &contract,
                expected_nonce,
                ComparisonLimits::default()
            ),
            Err(super::super::n1::BindingError::Incomplete(
                Incomplete::InvalidState
            ))
        ));
    }

    #[test]
    fn n1_raw_literal_projection_borrows_its_own_capture() {
        use super::super::n1::{ObservedValue, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("wide_trap").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits::default(),
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        assert!(session.advance().is_err());
        let index = {
            let capture = session.capture();
            capture
                .records
                .iter()
                .position(|record| {
                    matches!(record,
                Record::Meta(Part::N1Pending, words) if words[2] == 3 && words[4] == 1)
                })
                .unwrap()
        };
        let bound = guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .unwrap();
        match bound.observed_value(index, 10_000_000).unwrap() {
            ObservedValue::Range { nominal, bits } => {
                assert_eq!(nominal, 0xffff_fffd);
                assert_eq!(*bits, 1);
            }
            _ => panic!("raw literal must project to its transient range"),
        }
        assert!(matches!(
            bound.observed_value(index, 1),
            Err(Incomplete::Work)
        ));
        assert!(matches!(
            bound.observed_value(0, 10_000_000),
            Err(Incomplete::InvalidState)
        ));
    }

    #[test]
    fn n1_publication_projection_retains_failed_right_literal_cut() {
        use super::super::n1::{ObservedValue, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("wide_trap").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits {
                steps: 100,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 951,
                ..ExecutionLimits::default()
            },
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        assert!(session.advance().is_err());
        let bound = guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .unwrap();
        let publications = bound
            .project_publications(4096, 10_000_000, 67_108_864)
            .unwrap();
        let last = publications.rows().last().unwrap();
        assert!(!last.succeeded);
        assert!(
            last.pending_record < last.storage_cut_record
                && last.storage_cut_record < last.result_record
        );
        assert!(
            matches!(bound.observed_value(last.pending_record, 10_000_000),
            Ok(ObservedValue::Range { nominal: 0xffff_fffd, bits }) if *bits == 1)
        );
        assert!(matches!(
            bound.project_publications(4096, 1, 67_108_864),
            Err(Incomplete::Work)
        ));
        assert!(matches!(
            bound.project_publications(4096, 10_000_000, 0),
            Err(Incomplete::UncoveredState)
        ));
    }

    #[test]
    fn n1_actual_queue_push_substitution_is_not_a_valid_local_capture() {
        use super::super::n1::SyntheticCaptureGuard;
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("short").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits {
                steps: 4,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 544,
                ..ExecutionLimits::default()
            },
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        assert!(session.advance().is_ok());
        assert!(guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .is_ok());
        let (value_index, original_value) = {
            let mut observation = session.machine().observation.borrow_mut();
            let capture = observation.as_mut().unwrap();
            let marker = capture
                .records
                .iter()
                .position(|record| {
                    matches!(record,
                Record::Meta(Part::N1SlotTransition, words) if words[1] == 7)
                })
                .unwrap();
            let index = marker + 2;
            let original = capture.records[index];
            let Record::Meta(Part::N1SlotAfter, mut words) = original else {
                panic!("actual push must have a fixed after image");
            };
            assert_eq!(words[1], 1); // false Bool publication
                                     // The altered true value is individually well-shaped; it must
                                     // fail against this same session's actual later operand snapshot.
            words[4] = 1;
            capture.records[index] = Record::Meta(Part::N1SlotAfter, words);
            (index, original)
        };
        assert!(matches!(
            guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
            Err(super::super::n1::BindingError::Incomplete(
                Incomplete::InvalidState
            ))
        ));
        session
            .machine()
            .observation
            .borrow_mut()
            .as_mut()
            .unwrap()
            .records[value_index] = original_value;
        assert!(guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .is_ok());
        let (origin_index, original_origin) = {
            let mut observation = session.machine().observation.borrow_mut();
            let capture = observation.as_mut().unwrap();
            let marker = capture
                .records
                .iter()
                .position(|record| matches!(record, Record::Meta(Part::N1QueuePush, _)))
                .unwrap();
            let index = marker + 1;
            let original = capture.records[index];
            let Record::Meta(Part::N1TaskOriginA, mut words) = original else {
                panic!("root Drive must retain its actual origin");
            };
            assert_eq!(words[6], 0);
            words[6] = 1;
            capture.records[index] = Record::Meta(Part::N1TaskOriginA, words);
            (index, original)
        };
        assert!(matches!(
            guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
            Err(super::super::n1::BindingError::Incomplete(
                Incomplete::InvalidState
            ))
        ));
        session
            .machine()
            .observation
            .borrow_mut()
            .as_mut()
            .unwrap()
            .records[origin_index] = original_origin;
        assert!(guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .is_ok());
        {
            let mut observation = session.machine().observation.borrow_mut();
            let capture = observation.as_mut().unwrap();
            let marker = capture
                .records
                .iter()
                .position(|record| matches!(record, Record::Meta(Part::N1QueuePush, _)))
                .unwrap();
            let Some(Record::Continuation(frame)) = capture.records.get_mut(marker + 3) else {
                panic!("queue push lacks its actual task descriptor");
            };
            *frame = frame.checked_add(1).unwrap();
        }
        assert!(matches!(
            guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
            Err(super::super::n1::BindingError::Incomplete(
                Incomplete::InvalidState
            ))
        ));
    }

    #[test]
    fn n1_actual_noop_let_reinitialization_cannot_be_omitted() {
        use super::super::n1::SyntheticCaptureGuard;
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("trap").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits::default(),
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        assert!(session.advance().is_err());
        assert!(guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .is_ok());
        {
            let mut observation = session.machine().observation.borrow_mut();
            let capture = observation.as_mut().unwrap();
            let index = capture
                .records
                .iter()
                .position(|record| {
                    matches!(record,
                Record::Meta(Part::N1SlotTransition, words)
                    if words[1] == 9 && words[6] == 0 && words[7] == 0)
                })
                .unwrap();
            assert!(matches!(
                capture.records.get(index + 1),
                Some(Record::Meta(Part::N1SlotBefore, _))
            ));
            assert!(matches!(
                capture.records.get(index + 2),
                Some(Record::Meta(Part::N1SlotAfter, _))
            ));
            drop(capture.records.drain(index..index + 3));
            // Isolate the omitted no-op transition guard, not the outer seal.
            capture.sealed_count = Some(capture.records.len());
        }
        assert!(matches!(
            guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
            Err(super::super::n1::BindingError::Incomplete(
                Incomplete::InvalidState
            ))
        ));
    }

    #[test]
    fn n1_let_continuing_drive_must_match_its_actual_frame_and_origin_once() {
        use super::super::n1::SyntheticCaptureGuard;
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("trap").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits::default(),
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        assert!(session.advance().is_err());
        let mut held = session.machine().observation.borrow_mut();
        let capture = held.as_mut().unwrap();
        let limits = ComparisonLimits::default();
        let check = |capture: &Capture| {
            n1_predecessor_projection(capture, &contract, limits, &mut Work(limits.work))
                .map(|projection| projection.is_some())
        };
        assert_eq!(check(capture), Ok(true));
        let first_reinit = capture
            .records
            .iter()
            .position(|record| {
                matches!(record,
            Record::Meta(Part::N1SlotTransition, words) if words[1] == 9)
            })
            .unwrap();
        let push = (0..first_reinit).rev().find(|&index|
            matches!(capture.records.get(index), Some(Record::Meta(Part::N1QueuePush, _)))
            && matches!(capture.records.get(index + 4), Some(Record::Meta(Part::Task, words)) if words[0] == 0)
        ).unwrap();
        let end = (push + 1..first_reinit)
            .find(|&index| matches!(capture.records[index], Record::Meta(Part::N1QueueEnd, _)))
            .unwrap();
        let original = capture.records.clone();

        // The first push after reinitialization is the exact Commit derived
        // from that Let, even when queue allocation produced an intervening
        // storage cut. Test the push itself, not only its eventual consumer.
        let commit = (first_reinit + 3..original.len())
            .find(|&index| matches!(original[index], Record::Meta(Part::N1QueuePush, _)))
            .unwrap();
        let commit_end = (commit + 1..original.len())
            .find(|&index| matches!(original[index], Record::Meta(Part::N1QueueEnd, _)))
            .unwrap();
        assert!(matches!(original[commit + 4], Record::Meta(Part::Task, words) if words[0] == 11));
        let Record::Destination(commit_frame, commit_place, None) = original[commit + 5] else {
            panic!("missing Let Commit destination");
        };
        let hir::Place::Local(commit_local) = commit_place else {
            panic!("Let Commit did not target a local");
        };

        let redirected = hir::Place::Local(hir::LocalId(commit_local.0.checked_add(1).unwrap()));
        capture.records[commit + 5] = Record::Destination(commit_frame, redirected, None);
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        assert!(N1_LET_COMMIT_GUARD_REACHED.with(std::cell::Cell::get));
        capture.records.clone_from(&original);

        // Redirect every later copy of this destination and its associated
        // local-slot transitions too. The source-bound guard must still reject
        // at the original push, before relying on those matching copies.
        let mut copied_destinations = 0;
        let mut slot_transitions = 0;
        for record in &mut capture.records[commit + 5..] {
            match record {
                Record::Destination(frame, place, None)
                    if *frame == commit_frame && *place == commit_place =>
                {
                    *place = redirected;
                    copied_destinations += 1;
                }
                Record::Meta(Part::N1SlotTransition, words)
                    if words[2] == commit_frame
                        && words[3] == 2
                        && words[4] == commit_local.0 as u64 =>
                {
                    words[4] = commit_local.0.checked_add(1).unwrap() as u64;
                    slot_transitions += 1;
                }
                _ => (),
            }
        }
        assert!(copied_destinations > 1 && slot_transitions > 0);
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        assert!(N1_LET_COMMIT_GUARD_REACHED.with(std::cell::Cell::get));
        capture.records.clone_from(&original);

        let wrong_frame = commit_frame.checked_add(1).unwrap();
        capture.records[commit + 3] = Record::Continuation(wrong_frame);
        capture.records[commit + 5] = Record::Destination(wrong_frame, commit_place, None);
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        assert!(N1_LET_COMMIT_GUARD_REACHED.with(std::cell::Cell::get));
        capture.records.clone_from(&original);

        let Record::Meta(Part::N1TaskOriginA, mut commit_origin) = original[commit + 1] else {
            panic!("missing Commit origin");
        };
        commit_origin[4] = commit_origin[4].checked_add(1).unwrap();
        capture.records[commit + 1] = Record::Meta(Part::N1TaskOriginA, commit_origin);
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        assert!(N1_LET_COMMIT_GUARD_REACHED.with(std::cell::Cell::get));
        capture.records.clone_from(&original);

        let Record::Meta(Part::Task, mut commit_task) = original[commit + 4] else {
            panic!("missing Commit task");
        };
        commit_task[0] = 14;
        capture.records[commit + 4] = Record::Meta(Part::Task, commit_task);
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        assert!(N1_LET_COMMIT_GUARD_REACHED.with(std::cell::Cell::get));
        capture.records.clone_from(&original);

        capture.records.splice(
            commit_end + 1..commit_end + 1,
            original[commit..=commit_end].iter().copied(),
        );
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        assert!(N1_LET_DUPLICATE_REJECTED.with(std::cell::Cell::get));
        capture.records.clone_from(&original);

        let Record::Continuation(frame) = original[push + 3] else {
            panic!("missing queued frame");
        };
        capture.records[push + 3] = Record::Continuation(frame.checked_add(1).unwrap());
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        capture.records.clone_from(&original);

        let Record::Meta(Part::N1TaskOriginA, mut origin) = original[push + 1] else {
            panic!("missing queued origin");
        };
        origin[4] = origin[4].checked_add(1).unwrap();
        capture.records[push + 1] = Record::Meta(Part::N1TaskOriginA, origin);
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        capture.records.clone_from(&original);

        let Record::Meta(Part::Task, mut task) = original[push + 4] else {
            panic!("missing queued task");
        };
        task[0] = 14; // A same-frame Return is not the continuing Drive.
        capture.records[push + 4] = Record::Meta(Part::Task, task);
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        capture.records.clone_from(&original);

        let duplicate = original[push..=end].to_vec();
        capture.records.splice(end + 1..end + 1, duplicate);
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        capture.records.clone_from(&original);

        // Preserve a structurally plausible successful prefix while changing
        // only its first selected Let lookup request. The correct size must
        // come from that frame's slots and approved schedule, not the row.
        let lookup = (end + 1..first_reinit)
            .find(|&index| matches!(original[index], Record::Cut(Cut::Storage(_), ..)))
            .unwrap();
        let Record::Cut(Cut::Storage(bytes), fuel, frames, span, expression, terminal) =
            original[lookup]
        else {
            unreachable!()
        };
        capture.records[lookup] = Record::Cut(
            Cut::Storage(bytes.checked_add(1).unwrap()),
            fuel,
            frames,
            span,
            expression,
            terminal,
        );
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        capture.records.clone_from(&original);

        // Co-mutate the cut and accounting to match a forged spare slot.
        // The expected reference capacity comes from the independent slot
        // transition ledger, not this snapshot's capacity claim.
        let accounting = (lookup + 1..first_reinit)
            .find(|&index| matches!(original[index], Record::Accounting(_, Some(_))))
            .unwrap();
        let selected_frame = (lookup + 1..accounting)
            .find(|&index| {
                matches!(original[index],
            Record::Frame(id, ..) if id == frame)
            })
            .unwrap();
        let frame_storage = selected_frame + 1;
        assert!(matches!(original[frame_storage], Record::FrameStorage(0)));
        assert_eq!(bytes, contract.schedule().machine[3]);
        let Record::Accounting(execution, Some(storage)) = original[accounting] else {
            unreachable!()
        };
        capture.records[lookup] =
            Record::Cut(Cut::Storage(0), fuel, frames, span, expression, terminal);
        capture.records[frame_storage] = Record::FrameStorage(1);
        capture.records[accounting] =
            Record::Accounting(execution, Some(storage.checked_add(bytes).unwrap()));
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        drop(held);
        assert!(matches!(
            guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
            Err(super::super::n1::BindingError::Incomplete(
                Incomplete::InvalidState
            ))
        ));
        let mut held = session.machine().observation.borrow_mut();
        let capture = held.as_mut().unwrap();
        capture.records.clone_from(&original);

        // Move the actual reinitialization triplet ahead of the continuing
        // Drive. This preserves its bytes but violates the machine ordering.
        let reinitialization = original[first_reinit..first_reinit + 3].to_vec();
        capture.records.drain(first_reinit..first_reinit + 3);
        capture.records.splice(push..push, reinitialization);
        assert!(matches!(check(capture), Err(Incomplete::InvalidState)));
        capture.records.clone_from(&original);
        assert_eq!(check(capture), Ok(true));
        capture.records[lookup] = Record::Cut(
            Cut::Storage(bytes.checked_add(1).unwrap()),
            fuel,
            frames,
            span,
            expression,
            terminal,
        );
        drop(held);
        assert!(matches!(
            guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
            Err(super::super::n1::BindingError::Incomplete(
                Incomplete::InvalidState
            ))
        ));
        {
            let mut held = session.machine().observation.borrow_mut();
            held.as_mut().unwrap().records[lookup] = original[lookup];
        }
        assert!(guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .is_ok());
        drop(guard);
    }

    #[test]
    fn n1_failed_first_let_lookup_keeps_the_continuing_drive_without_reinitialization() {
        use super::super::n1::SyntheticCaptureGuard;
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("trap").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(2).unwrap();
        let run_limits = Limits {
            records: 262_144,
            work: 10_000_000,
            storage: 67_108_864,
            lineage: 128,
        };

        // Derive the first actual Let lookup's attempted growth from a
        // separate successful prefix; never change a limit mid-invocation.
        let (before, requested, expected_drive) = {
            let guard = SyntheticCaptureGuard::arm_synthetic(
                issuer.issue_synthetic().unwrap(),
                ComparisonLimits::default().work,
            )
            .unwrap();
            let mut session =
                Session::new(&contract, ExecutionLimits::default(), run_limits).unwrap();
            assert!(session.advance().is_err());
            let capture = session.capture();
            let reinit = capture
                .records
                .iter()
                .position(|record| {
                    matches!(record,
                Record::Meta(Part::N1SlotTransition, words) if words[1] == 9)
                })
                .unwrap();
            let drive = (0..reinit).rev().find(|&index|
                matches!(capture.records.get(index), Some(Record::Meta(Part::N1QueuePush, _)))
                && matches!(capture.records.get(index + 4), Some(Record::Meta(Part::Task, words)) if words[0] == 0)
            ).unwrap();
            let end = (drive + 1..reinit)
                .find(|&index| matches!(capture.records[index], Record::Meta(Part::N1QueueEnd, _)))
                .unwrap();
            let expected_drive = capture.records[drive..=end].to_vec();
            let (cut, requested) = (end + 1..reinit)
                .find_map(|index| match capture.records[index] {
                    Record::Cut(Cut::Storage(bytes), ..) => Some((index, bytes)),
                    _ => None,
                })
                .unwrap();
            let before = capture.records[cut + 1..reinit]
                .iter()
                .find_map(|record| match record {
                    Record::Accounting(_, Some(storage)) => Some(*storage),
                    _ => None,
                })
                .unwrap();
            assert!(
                requested > 0,
                "first Let must require slot growth for this control"
            );
            drop(capture);
            drop(guard);
            (before, requested, expected_drive)
        };
        let limit = before
            .checked_add(requested)
            .and_then(|value| value.checked_sub(1))
            .unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits {
                working_storage: limit,
                ..ExecutionLimits::default()
            },
            run_limits,
        )
        .unwrap();
        assert!(session.advance().is_err());
        {
            let capture = session.capture();
            let drive = capture
                .records
                .windows(expected_drive.len())
                .position(|records| records == expected_drive.as_slice())
                .expect("the actual first-Let continuing Drive must be reached");
            assert!(!capture.records.iter().any(|record| matches!(record,
                Record::Meta(Part::N1SlotTransition, words) if words[1] == 9)));
            let cut = (drive + expected_drive.len()..capture.records.len())
                .find(|&index| matches!(capture.records[index], Record::Cut(Cut::Storage(_), ..)))
                .unwrap();
            assert!(
                matches!(capture.records[cut], Record::Cut(Cut::Storage(bytes), ..) if bytes == requested)
            );
            let actual = capture.records[cut + 1..]
                .iter()
                .find_map(|item| match item {
                    Record::Accounting(_, Some(storage)) => Some(*storage),
                    _ => None,
                });
            assert_eq!(actual, Some(before));
            assert!(capture
                .records
                .iter()
                .any(|record| matches!(record, Record::Limit("working storage"))));
        }
        // The valid terminal prefix has no invented reinitialization witness.
        assert!(guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .is_ok());
    }

    #[test]
    fn n1_failed_commit_allocation_retains_the_let_reinitialization() {
        use super::super::n1::SyntheticCaptureGuard;
        use crate::execution::native::carrier::NonceIssuer;

        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("trap").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(2).unwrap();
        let run_limits = Limits {
            records: 262_144,
            work: 10_000_000,
            storage: 67_108_864,
            lineage: 128,
        };

        // Observe the real post-reinitialization queue-growth request first;
        // the second invocation fixes its limit before execution begins.
        let (before, requested) = {
            let guard = SyntheticCaptureGuard::arm_synthetic(
                issuer.issue_synthetic().unwrap(),
                ComparisonLimits::default().work,
            )
            .unwrap();
            let mut session =
                Session::new(&contract, ExecutionLimits::default(), run_limits).unwrap();
            assert!(session.advance().is_err());
            let capture = session.capture();
            let reinit = capture
                .records
                .iter()
                .position(|record| {
                    matches!(record,
                Record::Meta(Part::N1SlotTransition, words) if words[1] == 9)
                })
                .unwrap();
            let commit = (reinit + 3..capture.records.len())
                .find(|&index| matches!(capture.records[index], Record::Meta(Part::N1QueuePush, _)))
                .unwrap();
            assert!(matches!(capture.records[commit + 4],
                Record::Meta(Part::Task, words) if words[0] == 11));
            let cut = (reinit + 3..commit).find(|&index|
                matches!(capture.records[index], Record::Cut(Cut::Storage(bytes), ..) if bytes > 0))
                .expect("fixture must reach an actual Commit queue-growth request");
            let Record::Cut(Cut::Storage(requested), ..) = capture.records[cut] else {
                unreachable!()
            };
            let before = capture.records[cut + 1..commit]
                .iter()
                .find_map(|record| match record {
                    Record::Accounting(_, Some(storage)) => Some(*storage),
                    _ => None,
                })
                .unwrap();
            drop(capture);
            drop(guard);
            (before, requested)
        };
        let limit = before
            .checked_add(requested)
            .and_then(|n| n.checked_sub(1))
            .unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits {
                working_storage: limit,
                ..ExecutionLimits::default()
            },
            run_limits,
        )
        .unwrap();
        assert!(session.advance().is_err());
        {
            let capture = session.capture();
            let reinit = capture
                .records
                .iter()
                .position(|record| {
                    matches!(record,
                Record::Meta(Part::N1SlotTransition, words) if words[1] == 9)
                })
                .unwrap();
            let cut = (reinit + 3..capture.records.len())
                .find(|&index| {
                    matches!(capture.records[index],
                    Record::Cut(Cut::Storage(bytes), ..) if bytes == requested)
                })
                .unwrap();
            let actual_before = capture.records[cut + 1..]
                .iter()
                .find_map(|record| match record {
                    Record::Accounting(_, Some(storage)) => Some(*storage),
                    _ => None,
                });
            assert_eq!(actual_before, Some(before));
            assert!(!capture.records[reinit + 3..]
                .iter()
                .any(|record| matches!(record, Record::Meta(Part::N1QueuePush, _))));
            assert!(capture
                .records
                .iter()
                .any(|record| matches!(record, Record::Limit("working storage"))));
        }
        assert!(guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .is_ok());
    }

    #[test]
    fn n1_reused_next_lookup_requires_zero_bytes_and_retains_its_witness_before_fuel_stop() {
        use super::super::n1::SyntheticCaptureGuard;
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("compute").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(2).unwrap();
        {
            let issued = issuer.issue_synthetic().unwrap();
            let nonce = issued.value();
            let guard =
                SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work)
                    .unwrap();
            let mut session = Session::new(
                &contract,
                ExecutionLimits {
                    steps: 37,
                    call_depth: 2,
                    expression_depth: 2,
                    working_storage: 1328,
                    ..ExecutionLimits::default()
                },
                Limits {
                    records: 262_144,
                    work: 10_000_000,
                    storage: 67_108_864,
                    lineage: 128,
                },
            )
            .unwrap();
            assert!(session.advance().is_err());
            assert!(guard
                .validate(&session, &contract, nonce, ComparisonLimits::default())
                .is_ok());
        }
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits {
                steps: 38,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 1328,
                ..ExecutionLimits::default()
            },
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        assert!(session.advance().is_err());
        assert!(guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .is_ok());
        let (lookup, reinit, saved) = {
            let capture = session.capture();
            let witnesses: Vec<_> = capture
                .records
                .iter()
                .enumerate()
                .filter_map(|(index, record)| match record {
                    Record::Meta(Part::N1SlotTransition, words)
                        if words[1] == 9 && words[3] == 2 && words[4] == 1 =>
                    {
                        Some(index)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(witnesses.len(), 2);
            let reinit = witnesses[1];
            let drive = (witnesses[0] + 1..reinit).rev().find(|&index|
                matches!(capture.records.get(index), Some(Record::Meta(Part::N1QueuePush, _)))
                && matches!(capture.records.get(index + 4), Some(Record::Meta(Part::Task, words)) if words[0] == 0)
            ).unwrap();
            let end = (drive + 1..reinit)
                .find(|&index| matches!(capture.records[index], Record::Meta(Part::N1QueueEnd, _)))
                .unwrap();
            let lookup = (end + 1..reinit)
                .find(|&index| matches!(capture.records[index], Record::Cut(Cut::Storage(_), ..)))
                .unwrap();
            assert!(matches!(
                capture.records[lookup],
                Record::Cut(Cut::Storage(0), ..)
            ));
            (lookup, reinit, capture.records[lookup])
        };
        {
            let mut held = session.machine().observation.borrow_mut();
            let capture = held.as_mut().unwrap();
            let Record::Cut(Cut::Storage(_), fuel, frames, span, expression, terminal) = saved
            else {
                unreachable!()
            };
            capture.records[lookup] =
                Record::Cut(Cut::Storage(1), fuel, frames, span, expression, terminal);
        }
        assert!(matches!(
            guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
            Err(super::super::n1::BindingError::Incomplete(
                Incomplete::InvalidState
            ))
        ));
        {
            let mut held = session.machine().observation.borrow_mut();
            let capture = held.as_mut().unwrap();
            capture.records[lookup] = saved;
            assert!(matches!(
                capture.records.get(reinit + 1),
                Some(Record::Meta(Part::N1SlotBefore, _))
            ));
            assert!(matches!(
                capture.records.get(reinit + 2),
                Some(Record::Meta(Part::N1SlotAfter, _))
            ));
            capture.records.drain(reinit..reinit + 3);
            // Preserve outer seal so the source-order/witness guard is tested.
            capture.sealed_count = Some(capture.records.len());
        }
        assert!(matches!(
            guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
            Err(super::super::n1::BindingError::Incomplete(
                Incomplete::InvalidState
            ))
        ));
        // This unmodified omission is rejected earlier by the continuing-Drive
        // ordering guard. It does not isolate the pre-cut witness guard.
        assert_eq!(N1_MISSING_WITNESS_AT_CUT.with(std::cell::Cell::get), None);

        // Isolate that guard with a synthetic terminal transition immediately
        // after the affordable lookup. This is a deliberately malformed
        // negative prefix, not evidence of an actual machine observation.
        {
            let mut held = session.machine().observation.borrow_mut();
            let capture = held.as_mut().unwrap();
            let Record::Cut(_, fuel, frames, span, expression, _) = saved else {
                unreachable!()
            };
            capture.records.insert(
                reinit,
                Record::Cut(Cut::Transition, fuel, frames, span, expression, true),
            );
            capture.sealed_count = Some(capture.records.len());
        }
        assert!(matches!(
            guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
            Err(super::super::n1::BindingError::Incomplete(
                Incomplete::InvalidState
            ))
        ));
        assert_eq!(
            N1_MISSING_WITNESS_AT_CUT.with(std::cell::Cell::get),
            Some(true)
        );
    }

    #[test]
    fn n1_actual_root_record_move_requires_its_own_lookup_cut() {
        use super::super::n1::{BindingError, ObservedCutKind, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;

        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let root = executable.entry("compute").unwrap();
        let contract =
            contract::Contract::extract(&executable, root, contract::Limits::default()).unwrap();
        let definition = executable.function(root).unwrap();
        let mut returns = definition
            .blocks()
            .filter_map(|(_, block)| match block.terminator() {
                Terminator::Return { value } => Some(value),
                _ => None,
            });
        let return_value = returns.next().unwrap();
        assert!(returns.next().is_none());
        let ExprKind::Local(local) = &return_value.kind else {
            panic!("expected the original root record local");
        };
        let local = *local;
        let (_, site) = contract
            .expressions()
            .iter()
            .find(|(expression, _)| std::ptr::eq(*expression, return_value))
            .unwrap();

        for fuel in [1674, 1675] {
            // Interpreter evidence contains full snapshots, including queued
            // task descriptors and live values, at every observed cut.
            let limits = ComparisonLimits {
                records: 524_288,
                work: 50_000_000,
                storage: 134_217_728,
                ..ComparisonLimits::default()
            };
            let issuer = NonceIssuer::new(1).unwrap();
            let issued = issuer.issue_synthetic().unwrap();
            let nonce = issued.value();
            let guard = SyntheticCaptureGuard::arm_synthetic(issued, limits.work).unwrap();
            let mut session = Session::new(
                &contract,
                ExecutionLimits {
                    steps: fuel,
                    call_depth: 2,
                    expression_depth: 2,
                    working_storage: 1328,
                    ..ExecutionLimits::default()
                },
                Limits {
                    records: limits.records,
                    work: limits.work,
                    storage: limits.storage,
                    lineage: 128,
                },
            )
            .unwrap();
            if fuel == 1674 {
                let failure = session.advance().unwrap_err();
                assert!(matches!(failure.kind, ErrorKind::ConfiguredLimit("steps")));
                assert_eq!(failure.expression, Some(return_value.span));
                assert_eq!(session.completeness(), Ok(()));
                let bound = guard.validate(&session, &contract, nonce, limits).unwrap();
                let terminal = bound
                    .project_terminal(limits.records, limits.work, limits.storage)
                    .unwrap();
                assert_eq!(terminal.primary_tag, 4);
                assert_eq!(terminal.failed_cut.unwrap().fuel_observed, 1674);
                continue;
            }
            assert!(matches!(session.advance().unwrap(),
                ExecutionResult::Value(RuntimeValue::Record { fields, .. }) if
                    fields.iter().any(|(field, value)| field.0 == 0 && value.value == 140)
                        && fields.iter().any(|(field, value)| field.0 == 1 && value.value == 0)));
            assert_eq!(session.completeness(), Ok(()));
            {
                let bound = guard.validate(&session, &contract, nonce, limits).unwrap();
                let cuts = bound
                    .project_cuts(limits.records, limits.work, limits.storage)
                    .unwrap();
                let mut census = [0; 4];
                for cut in cuts.rows() {
                    let dimension = match cut.kind {
                        ObservedCutKind::Fuel => 0,
                        ObservedCutKind::Depth => 1,
                        ObservedCutKind::ExpressionDepth(_) => 2,
                        ObservedCutKind::Storage(_) => 3,
                        _ => continue,
                    };
                    census[dimension] += 1;
                }
                // EV2 section 4 specifies this nominal census for compute.
                assert_eq!(census, [1675, 66, 1092, 1425]);
                assert_eq!(census.iter().sum::<usize>(), 4258);
            }
            let original = session.capture().records.clone();
            let eval = original
                .windows(4)
                .position(|window| {
                    matches!(window, [Record::Executing, Record::Continuation(_),
                    Record::Meta(Part::Task, task), Record::Expression(expression)]
                    if task[0] == 1 && expression == site)
                })
                .unwrap();
            let moved = (eval + 4..original.len())
                .find(|&index| {
                    matches!(original[index], Record::Meta(Part::N1SlotTransition, row)
                    if row[1] == 3 && row[3] == 2 && row[4] == local.0 as u64)
                })
                .unwrap();
            let lookup = (eval + 4..moved)
                .find(|&index| matches!(original[index], Record::Cut(Cut::Storage(0), ..)))
                .unwrap();
            let operand_publication = (moved + 3..original.len())
                .find(|&index| matches!(original[index], Record::Cut(Cut::Storage(_), ..)))
                .unwrap();
            let return_publication = (operand_publication + 1..original.len())
                .find(|&index| matches!(original[index], Record::Cut(Cut::Storage(_), ..)))
                .unwrap();
            let storage = |cut: usize| {
                let Record::Cut(Cut::Storage(delta), ..) = original[cut] else {
                    unreachable!()
                };
                let (accounting, before) = original
                    .iter()
                    .enumerate()
                    .skip(cut + 1)
                    .find_map(|(index, record)| match *record {
                        Record::Accounting(_, Some(before)) => Some((index, before)),
                        _ => None,
                    })
                    .unwrap();
                (before, delta, accounting + 3)
            };
            assert!(
                lookup < moved
                    && moved < operand_publication
                    && operand_publication < return_publication
            );
            assert_eq!(storage(lookup), (1264, 0, moved));
            assert_eq!(
                (
                    storage(operand_publication).0,
                    storage(operand_publication).1
                ),
                (1216, 48)
            );
            assert_eq!(
                (storage(return_publication).0, storage(return_publication).1),
                (1216, 48)
            );
            let source_slot = (lookup + 1..moved)
                .find(|&index| original[index] == Record::Slot(hir::Place::Local(local), 1))
                .unwrap();

            let Record::Cut(_, steps, frames, origin, expression, terminal) = original[lookup]
            else {
                unreachable!()
            };
            let mutations = [
                "omit",
                "duplicate",
                "after Move",
                "wrong delta",
                "wrong origin",
                "wrong expression",
                "wrong local",
                "wrong custody",
                "substitute operand publication",
                "substitute Return publication",
            ];
            for mutation in mutations {
                {
                    let mut observation = session.machine().observation.borrow_mut();
                    let capture = observation.as_mut().unwrap();
                    let rows = &mut capture.records;
                    rows.clear();
                    assert!(original.len() + (moved - lookup) <= rows.capacity());
                    rows.extend_from_slice(&original);
                    match mutation {
                        "omit" => drop(rows.drain(lookup..moved)),
                        "duplicate" => {
                            drop(rows.splice(moved..moved, original[lookup..moved].iter().copied()))
                        }
                        "after Move" => rows[lookup..moved + 3].rotate_left(moved - lookup),
                        "wrong delta" => {
                            rows[lookup] = Record::Cut(
                                Cut::Storage(1),
                                steps,
                                frames,
                                origin,
                                expression,
                                terminal,
                            )
                        }
                        "wrong origin" => {
                            rows[lookup] = Record::Cut(
                                Cut::Storage(0),
                                steps,
                                frames,
                                return_value.span,
                                expression,
                                terminal,
                            )
                        }
                        "wrong expression" => {
                            rows[lookup] =
                                Record::Cut(Cut::Storage(0), steps, frames, origin, None, terminal)
                        }
                        "wrong local" => {
                            let Record::Meta(Part::N1SlotTransition, mut words) = rows[moved]
                            else {
                                unreachable!()
                            };
                            words[4] += 1;
                            rows[moved] = Record::Meta(Part::N1SlotTransition, words);
                        }
                        "wrong custody" => {
                            rows[source_slot] = Record::Slot(hir::Place::Local(local), 2)
                        }
                        _ => {
                            let donor = if mutation == "substitute operand publication" {
                                operand_publication
                            } else {
                                assert_eq!(mutation, "substitute Return publication");
                                return_publication
                            };
                            drop(rows.splice(
                                lookup..moved,
                                original[donor..storage(donor).2].iter().copied(),
                            ));
                        }
                    }
                    // Preserve outer framing so the malformed relation reaches local validation.
                    let mut stamp = 0;
                    for record in rows.iter_mut() {
                        if let Record::Inventory(index, ..) = record {
                            *index = stamp;
                            stamp += 1;
                        }
                    }
                    capture.sealed_count = Some(rows.len());
                    assert!(
                        matches!(
                            n1_predecessor_projection(
                                capture,
                                &contract,
                                limits,
                                &mut Work(limits.work)
                            ),
                            Err(Incomplete::InvalidState)
                        ),
                        "{mutation}"
                    );
                }
                assert!(
                    matches!(
                        guard.validate(&session, &contract, nonce, limits),
                        Err(BindingError::Incomplete(Incomplete::InvalidState))
                    ),
                    "{mutation}"
                );
            }
        }
    }

    #[test]
    fn n1_task_projection_observes_short_circuit_without_inventing_rhs_work() {
        use super::super::n1::{ObservedTaskKind, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("short").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let left = contract
            .expressions()
            .iter()
            .find_map(|(expression, ordinal)| {
                matches!(&expression.kind, ExprKind::BoolLiteral(false)).then_some(*ordinal)
            })
            .unwrap();
        let rhs = contract
            .expressions()
            .iter()
            .find_map(|(expression, ordinal)| {
                matches!(
                    &expression.kind,
                    ExprKind::Binary {
                        op: BinaryOp::Equal,
                        ..
                    }
                )
                .then_some(*ordinal)
            })
            .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits::default(),
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        assert_eq!(
            session.advance().unwrap(),
            &ExecutionResult::Value(RuntimeValue::Bool(false))
        );
        let bound = guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .unwrap();
        let tasks = bound.project_tasks(4096, 10_000_000, 67_108_864).unwrap();
        let activations = bound
            .project_activations(16, 10_000_000, 67_108_864)
            .unwrap();
        assert_eq!(activations.rows().len(), 1);
        assert_eq!(activations.rows()[0].raw_frame, 0);
        assert_eq!(activations.rows()[0].activation, 1);
        assert_eq!(activations.rows()[0].parent_frame, None);
        assert_eq!(activations.rows()[0].function, FunctionId(4));
        let selected = tasks
            .iter()
            .find(|task| {
                matches!(task.kind,
            ObservedTaskKind::Eval { expression, .. } if expression == left)
            })
            .unwrap();
        assert_eq!(selected.function, FunctionId(4));
        assert_eq!(selected.block, crate::mir::BasicBlockId(0));
        assert_eq!(selected.frame, 0); // predecessor frame identity, not an N1 activation
        assert!(selected.enqueued_record < selected.record_index);
        assert!(selected
            .enqueued_by_task_record
            .is_some_and(|owner| owner < selected.enqueued_record));
        assert!(!tasks.iter().any(|task| matches!(task.kind, ObservedTaskKind::Eval { expression, .. } if expression == rhs)));
        assert!(!tasks
            .iter()
            .any(|task| matches!(task.kind, ObservedTaskKind::Invoke { .. })));
        assert!(matches!(
            bound.project_tasks(4096, 1, 67_108_864),
            Err(Incomplete::Work)
        ));
        assert!(matches!(
            bound.project_tasks(1, 10_000_000, 67_108_864),
            Err(Incomplete::Records)
        ));
        assert!(matches!(
            bound.project_tasks(4096, 10_000_000, 0),
            Err(Incomplete::UncoveredState)
        ));
    }

    #[test]
    fn n1_failed_fuel_still_retains_the_selected_task_observation() {
        use super::super::n1::{ObservedTaskKind, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("short").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let left = contract
            .expressions()
            .iter()
            .find_map(|(expression, ordinal)| {
                matches!(&expression.kind, ExprKind::BoolLiteral(false)).then_some(*ordinal)
            })
            .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits {
                steps: 3,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 544,
                ..ExecutionLimits::default()
            },
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        assert!(session.advance().is_err());
        {
            let capture = session.capture();
            assert!(!capture.records.iter().any(|record| matches!(record,
                Record::Meta(Part::N1Pending, words) if words[2] == 1)));
        }
        let bound = guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .unwrap();
        assert_eq!(bound.observed_primary().unwrap().tag(), 4);
        let tasks = bound.project_tasks(4096, 10_000_000, 67_108_864).unwrap();
        assert!(tasks.iter().any(|task| matches!(task.kind, ObservedTaskKind::Eval { expression, .. } if expression == left)));
        let terminal = bound
            .project_terminal(4096, 10_000_000, 67_108_864)
            .unwrap();
        assert_eq!(terminal.primary_tag, 4);
        let failed = terminal.failed_cut.unwrap();
        assert_eq!(failed.kind, super::super::n1::ObservedCutKind::Fuel);
        assert_eq!(failed.fuel_observed, 3);
        // A factual selected task does not grant publication or completion.
    }

    #[test]
    fn n1_storage_stop_preserves_the_attempted_high_water() {
        use super::super::n1::{ObservedCutKind, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("short").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits {
                steps: 4,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 543,
                ..ExecutionLimits::default()
            },
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        assert!(session.advance().is_err());
        let bound = guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .unwrap();
        let terminal = bound
            .project_terminal(4096, 10_000_000, 67_108_864)
            .unwrap();
        assert_eq!(terminal.primary_tag, 7);
        assert_eq!(terminal.attempted_storage_high, 544);
        let cut = terminal.failed_cut.unwrap();
        assert_eq!(cut.kind, ObservedCutKind::Storage(48));
        assert_eq!(cut.actual_storage, 496);
        // These are local cut facts, not a view seal or a queue proof.
    }

    #[test]
    #[allow(clippy::type_complexity)]
    fn n1_same_capture_successful_depth_maxima_are_not_attempted_depths() {
        use super::super::n1::{ObservedCutKind, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        // Independently specified FA4 positives. These check a partial local
        // projection; they do not establish an N1 view, ledger or native pass.
        let rows: [(&str, u64, usize, usize, usize, u32, u32, u32); 15] = [
            ("short", 4, 2, 1, 544, 1, 1, 6),
            ("short", 3, 2, 2, 544, 1, 1, 4),
            ("short", 4, 1, 2, 544, 1, 2, 2),
            ("short", 4, 2, 2, 544, 1, 2, 2),
            ("short", 4, 2, 2, 543, 1, 2, 7),
            ("wide_trap", 8, 1, 2, 952, 1, 2, 5),
            ("wide_trap", 8, 2, 1, 952, 1, 1, 6),
            ("wide_trap", 7, 2, 2, 952, 2, 2, 4),
            ("wide_trap", 8, 2, 2, 719, 2, 2, 7),
            ("wide_trap", 8, 2, 2, 951, 2, 2, 7),
            ("wide_trap", 8, 2, 2, 952, 2, 2, 3),
            ("trap", 18, 1, 2, 1_264, 1, 1, 5),
            ("trap", 18, 2, 1, 1_264, 2, 1, 6),
            ("compute", 1_675, 1, 2, 1_328, 1, 1, 5),
            ("compute", 1_675, 2, 1, 1_328, 2, 1, 6),
        ];
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let issuer = NonceIssuer::new(rows.len()).unwrap();
        for (root, fuel, call_limit, expression_limit, storage, call_max, expression_max, tag) in
            rows
        {
            let contract = contract::Contract::extract(
                &executable,
                executable.entry(root).unwrap(),
                contract::Limits::default(),
            )
            .unwrap();
            let issued = issuer.issue_synthetic().unwrap();
            let nonce = issued.value();
            let guard =
                SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work)
                    .unwrap();
            let mut session = Session::new(
                &contract,
                ExecutionLimits {
                    steps: fuel,
                    call_depth: call_limit,
                    expression_depth: expression_limit,
                    working_storage: storage,
                    ..ExecutionLimits::default()
                },
                Limits {
                    records: 262_144,
                    work: 10_000_000,
                    storage: 67_108_864,
                    lineage: 128,
                },
            )
            .unwrap();
            let result = session.advance();
            if tag == 2 {
                assert!(result.is_ok(), "{root}");
            } else {
                assert!(result.is_err(), "{root}");
            }
            let bound = guard
                .validate(&session, &contract, nonce, ComparisonLimits::default())
                .unwrap();
            let terminal = bound
                .project_terminal(4096, 10_000_000, 67_108_864)
                .unwrap();
            assert_eq!(
                (
                    terminal.primary_tag,
                    terminal.successful_call_depth_max,
                    terminal.successful_expression_depth_max
                ),
                (tag, call_max, expression_max),
                "{root}"
            );
            if tag == 5 {
                let cut = terminal.failed_cut.unwrap();
                assert_eq!((cut.kind, cut.frame_count), (ObservedCutKind::Depth, 1));
                if root == "wide_trap" {
                    let frame = terminal.final_frame.unwrap();
                    assert_eq!(
                        (
                            frame.raw_frame,
                            frame.function,
                            frame.block,
                            frame.parent_frame
                        ),
                        (0, FunctionId(6), crate::mir::BasicBlockId(0), None)
                    );
                }
            }
            if tag == 6 {
                assert_eq!(
                    terminal.failed_cut.unwrap().kind,
                    ObservedCutKind::ExpressionDepth(2)
                );
            }
            if root == "wide_trap" && storage == 951 {
                let cut = terminal.failed_cut.unwrap();
                assert_eq!(
                    (cut.kind, cut.actual_storage),
                    (ObservedCutKind::Storage(48), 904)
                );
            }
        }
    }

    #[test]
    fn n1_fa4_same_capture_depths_do_not_depend_on_a_changed_or_removed_peer() {
        use super::super::n1::SyntheticCaptureGuard;
        use crate::execution::native::carrier::NonceIssuer;
        let source = include_str!("../../../tests/bed_038_n1_data/computational.bow");
        let executable = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let peer_contract = contract::Contract::extract(
            &executable,
            executable.entry("short").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let local_contract = contract::Contract::extract(
            &executable,
            executable.entry("wide_trap").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(2).unwrap();
        // Establish the peer from its own completed capture first. The peer
        // is never consulted when validating the later local capture.
        let peer = {
            let issued = issuer.issue_synthetic().unwrap();
            let nonce = issued.value();
            let guard =
                SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work)
                    .unwrap();
            let mut session = Session::new(
                &peer_contract,
                ExecutionLimits {
                    steps: 4,
                    call_depth: 2,
                    expression_depth: 2,
                    working_storage: 544,
                    ..ExecutionLimits::default()
                },
                Limits {
                    records: 262_144,
                    work: 10_000_000,
                    storage: 67_108_864,
                    lineage: 128,
                },
            )
            .unwrap();
            assert!(session.advance().is_ok());
            assert!(guard
                .validate(&session, &peer_contract, nonce, ComparisonLimits::default())
                .is_ok());
            session
        };
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut local = Session::new(
            &local_contract,
            ExecutionLimits {
                steps: 8,
                call_depth: 2,
                expression_depth: 2,
                working_storage: 951,
                ..ExecutionLimits::default()
            },
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        assert!(local.advance().is_err());
        let local_depths = || {
            let bound = guard
                .validate(&local, &local_contract, nonce, ComparisonLimits::default())
                .unwrap();
            let terminal = bound
                .project_terminal(4096, 10_000_000, 67_108_864)
                .unwrap();
            (
                terminal.primary_tag,
                terminal.successful_call_depth_max,
                terminal.successful_expression_depth_max,
                terminal.attempted_storage_high,
            )
        };
        let original = local_depths();
        assert_eq!(original, (7, 2, 2, 952));
        let before = peer.capture().records.len();
        assert!(before > 0);
        peer.machine()
            .observation
            .borrow_mut()
            .as_mut()
            .unwrap()
            .records
            .clear();
        assert_eq!(peer.capture().records.len(), 0); // proves mutation was not a no-op
        assert_eq!(local_depths(), original);
        drop(peer);
        assert_eq!(local_depths(), original);
        // These are predecessor-local facts, not a sealed N1 correspondence.
    }

    #[test]
    fn n1_bound_capture_is_not_invalidated_by_a_peer_session() {
        use super::super::n1::{BindingError, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        let executable =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("demo").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let fixed = run(&contract);
        assert!(guard
            .validate(&fixed, &contract, nonce, ComparisonLimits::default())
            .is_ok());
        let peer = run(&contract);
        assert!(matches!(
            guard.validate(&peer, &contract, nonce, ComparisonLimits::default()),
            Err(BindingError::AssociationRejected)
        ));
        peer.machine()
            .observation
            .borrow_mut()
            .as_mut()
            .unwrap()
            .records
            .clear();
        assert!(guard
            .validate(&fixed, &contract, nonce, ComparisonLimits::default())
            .is_ok());
        drop(peer);
        assert!(guard
            .validate(&fixed, &contract, nonce, ComparisonLimits::default())
            .is_ok());
    }

    #[test]
    fn n1_same_session_observation_borrow_failure_remains_incomplete() {
        use super::super::n1::{BindingError, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        let executable =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("demo").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let session = run(&contract);
        {
            let bound = guard
                .validate(&session, &contract, nonce, ComparisonLimits::default())
                .unwrap();
            assert_eq!(bound.observed_primary().unwrap().tag(), 2);
        }
        let borrowed = session.machine().observation.borrow();
        super::super::n1::record_pending(
            &session.machine().observation,
            &session.machine().n1_observation_failed,
            None,
            None,
        );
        drop(borrowed);
        assert!(matches!(
            guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
            Err(BindingError::Incomplete(Incomplete::UncoveredState))
        ));
    }

    #[test]
    fn n1_validation_borrow_conflicts_are_incomplete_without_mutation() {
        use super::super::n1::{BindingError, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        let executable =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("demo").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let session = run(&contract);
        {
            let observation = session.machine().observation.borrow_mut();
            assert!(matches!(
                guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
                Err(BindingError::Incomplete(Incomplete::UncoveredState))
            ));
            drop(observation);
        }
        {
            let control = session.machine().control.borrow_mut();
            assert!(matches!(
                guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
                Err(BindingError::Incomplete(Incomplete::UncoveredState))
            ));
            drop(control);
        }
        assert!(guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .is_ok());
    }

    #[test]
    fn n1_nonce_log_scans_are_bounded_and_charged() {
        use super::super::n1::{BindingError, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        let executable =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("demo").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(2).unwrap();
        let first = issuer.issue_synthetic().unwrap();
        let second = issuer.issue_synthetic().unwrap();
        let nonce = second.value();
        assert!(matches!(
            SyntheticCaptureGuard::arm_synthetic(first, 1),
            Err(BindingError::Incomplete(Incomplete::Work))
        ));
        let guard = SyntheticCaptureGuard::arm_synthetic(second, 2).unwrap();
        let session = run(&contract);
        for work in [1, 2] {
            assert!(matches!(
                guard.validate(
                    &session,
                    &contract,
                    nonce,
                    ComparisonLimits {
                        work,
                        ..ComparisonLimits::default()
                    }
                ),
                Err(BindingError::Incomplete(Incomplete::Work))
            ));
        }
        assert!(guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .is_ok());
    }

    #[test]
    fn n1_capture_identity_stays_fixed_and_replaced_buffer_is_rejected() {
        use super::super::n1::{BindingError, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        let executable =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let contract = contract::Contract::extract(
            &executable,
            executable.entry("demo").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let mut session = Session::new(
            &contract,
            ExecutionLimits::default(),
            Limits {
                records: 262_144,
                work: 10_000_000,
                storage: 67_108_864,
                lineage: 128,
            },
        )
        .unwrap();
        let (original, initial_len) = {
            let capture = session.capture();
            assert!(capture.records.capacity() >= capture.limits.records);
            (capture.records.as_ptr() as usize, capture.records.len())
        };
        session.advance().unwrap();
        {
            let capture = session.capture();
            assert!(capture.records.len() > initial_len);
            assert_eq!(capture.records.as_ptr() as usize, original);
        }
        assert!(guard
            .validate(&session, &contract, nonce, ComparisonLimits::default())
            .is_ok());
        {
            let mut observer = session.machine().observation.borrow_mut();
            let capture = observer.as_mut().unwrap();
            let replacement = capture.records.clone();
            let previous = std::mem::replace(&mut capture.records, replacement);
            assert_ne!(capture.records.as_ptr(), previous.as_ptr());
        }
        assert!(matches!(
            guard.validate(&session, &contract, nonce, ComparisonLimits::default()),
            Err(BindingError::AssociationRejected)
        ));
    }

    #[test]
    fn n1_pending_values_must_match_the_actual_published_operand() {
        let value = [Record::Operand, Record::Bool(true)];
        let mut pending = [1, 7, 1, ABSENT, 1, 0, 0, 0];
        assert!(n1_value_matches_operand(pending, &value, 0));
        pending[4] = 0;
        assert!(!n1_value_matches_operand(pending, &value, 0));
        let range = [Record::Operand, Record::Range(hir::RangeTypeId(1), 64)];
        let range_pending = [1, 7, 2, 1, 64, 0, 0, 0];
        assert!(n1_value_matches_operand(range_pending, &range, 0));
        assert!(!n1_value_matches_operand(
            [1, 7, 2, 0, 64, 0, 0, 0],
            &range,
            0
        ));
    }

    #[test]
    fn n1_coordinated_pending_and_cut_row_omission_is_not_a_valid_projection() {
        use crate::execution::native::carrier::NonceIssuer;
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let c =
            contract::Contract::extract(&e, e.entry("demo").unwrap(), contract::Limits::default())
                .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let guard = super::super::n1::SyntheticCaptureGuard::arm_synthetic(
            issuer.issue_synthetic().unwrap(),
            ComparisonLimits::default().work,
        )
        .unwrap();
        let session = run(&c);
        let mut observer = session.machine().observation.borrow_mut();
        let capture = observer.as_mut().unwrap();
        capture
            .records
            .retain(|r| !matches!(r, Record::Meta(Part::N1Pending | Part::N1ValueCut, _)));
        // Model coordinated corruption of the seal as well as the two rows.
        capture.sealed_count = Some(capture.records.len());
        drop(observer);
        assert!(matches!(
            validate_single(&session, &c, ComparisonLimits::default()),
            Err(Incomplete::InvalidState)
        ));
        drop(guard);
    }

    #[test]
    fn n1_record_builder_rows_are_required_after_a_successful_cut() {
        use crate::execution::native::carrier::NonceIssuer;
        let source = "type A=range 0..10;type B=range 0..10;record R{x:A,y:B}fn demo()->R{return R{y:1,x:2};}";
        let e = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let c =
            contract::Contract::extract(&e, e.entry("demo").unwrap(), contract::Limits::default())
                .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let guard = super::super::n1::SyntheticCaptureGuard::arm_synthetic(
            issuer.issue_synthetic().unwrap(),
            ComparisonLimits::default().work,
        )
        .unwrap();
        let session = run(&c);
        assert!(validate_single(&session, &c, ComparisonLimits::default()).is_ok());
        let mut observer = session.machine().observation.borrow_mut();
        let capture = observer.as_mut().unwrap();
        capture
            .records
            .retain(|r| !matches!(r, Record::Meta(Part::N1Builder, _)));
        capture.sealed_count = Some(capture.records.len());
        drop(observer);
        assert!(matches!(
            validate_single(&session, &c, ComparisonLimits::default()),
            Err(Incomplete::InvalidState)
        ));
        drop(guard);
    }

    #[test]
    fn n1_constructor_witnesses_require_actual_predrain_operands() {
        use super::super::n1::{ObservedTaskKind, SyntheticCaptureGuard};
        use crate::execution::native::carrier::NonceIssuer;
        let source = "type A=range 0..10;type B=range 0..10;record R{x:A,y:B}fn demo()->R{return R{y:1,x:2};}";
        let e = prepare_execution(source, AdmissionLimits::default()).unwrap();
        let c =
            contract::Contract::extract(&e, e.entry("demo").unwrap(), contract::Limits::default())
                .unwrap();
        let issuer = NonceIssuer::new(1).unwrap();
        let issued = issuer.issue_synthetic().unwrap();
        let nonce = issued.value();
        let guard =
            SyntheticCaptureGuard::arm_synthetic(issued, ComparisonLimits::default().work).unwrap();
        let session = run(&c);
        let missing_operand = {
            let bound = guard
                .validate(&session, &c, nonce, ComparisonLimits::default())
                .unwrap();
            let tasks = bound.project_tasks(4096, 10_000_000, 67_108_864).unwrap();
            let action = tasks
                .iter()
                .find(|task| matches!(task.kind, ObservedTaskKind::Record { .. }))
                .unwrap()
                .record_index;
            let (children, charged) = bound.constructor_children(action, 10_000_000).unwrap();
            assert!(charged >= 128);
            assert_eq!(
                (
                    children[0].ordinal,
                    children[0].field.0,
                    children[0].nominal.0,
                    *children[0].value
                ),
                (0, 1, 1, 1)
            );
            assert_eq!(
                (
                    children[1].ordinal,
                    children[1].field.0,
                    children[1].nominal.0,
                    *children[1].value
                ),
                (1, 0, 0, 2)
            );
            assert_eq!(children[0].pending_record, children[1].pending_record);
            assert!(bound.constructor_children(action, 1).is_err());
            assert!(bound.constructor_children(action + 1, 10_000_000).is_err());
            children[0].operand_record
        };
        // Keep builder and pending/final-record rows while removing one
        // actual pre-drain operand witness. A final-record-only adapter must
        // not recover a valid local observation from the surviving values.
        let mut observer = session.machine().observation.borrow_mut();
        let capture = observer.as_mut().unwrap();
        assert!(matches!(capture.records[missing_operand], Record::Operand));
        capture.records.remove(missing_operand);
        assert!(capture
            .records
            .iter()
            .any(|r| matches!(r, Record::Meta(Part::N1Pending, words) if words[2] == 4)));
        capture.sealed_count = Some(capture.records.len());
        drop(observer);
        assert!(guard
            .validate(&session, &c, nonce, ComparisonLimits::default())
            .is_err());
    }
    #[test]
    fn valid_wrong_delivered_bool_is_different_from_the_independent_true_oracle() {
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let c =
            contract::Contract::extract(&e, e.entry("demo").unwrap(), contract::Limits::default())
                .unwrap();
        let a = run(&c);
        let mut b = run(&c);
        // A locally well-typed engine defect, with its actual primary outcome
        // changed too. It is not an observer/engine-state inconsistency.
        let Engine::Ordinary { outcome, .. } = &mut b.engine else {
            unreachable!()
        };
        *outcome = Some(Ok(ExecutionResult::Value(RuntimeValue::Bool(false))));
        let mut observer = b.machine().observation.borrow_mut();
        let record = observer
            .as_mut()
            .unwrap()
            .records
            .iter_mut()
            .rev()
            .find(|r| matches!(r, Record::Bool(_)))
            .unwrap();
        *record = Record::Bool(false);
        drop(observer);
        assert_eq!(
            a.primary().unwrap().unwrap(),
            &ExecutionResult::Value(RuntimeValue::Bool(true))
        );
        assert!(matches!(
            compare(&a, &b, ComparisonLimits::default()),
            Comparison::Different { .. }
        ));
    }
    #[test]
    fn a_forged_projection_cannot_contradict_the_actual_primary_outcome() {
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let c =
            contract::Contract::extract(&e, e.entry("demo").unwrap(), contract::Limits::default())
                .unwrap();
        let a = run(&c);
        let b = run(&c);
        let mut observer = b.machine().observation.borrow_mut();
        *observer
            .as_mut()
            .unwrap()
            .records
            .iter_mut()
            .rev()
            .find(|r| matches!(r, Record::Bool(_)))
            .unwrap() = Record::Bool(false);
        drop(observer);
        assert_eq!(
            compare(&a, &b, ComparisonLimits::default()),
            Comparison::Inconclusive(Incomplete::InvalidState)
        );
    }
    #[test]
    fn fresh_selected_realms_preserve_one_identity_correspondence() {
        use crate::trusted::{Grants, Scenario, Selection};
        let selection = Selection::sensor_demo(Scenario::Sample, Grants::ALL, &["sample"]).unwrap();
        let e = prepare_execution_with_profile(
            include_str!("../../../../examples/sensor_finish.bow"),
            AdmissionLimits::default(),
            &selection,
        )
        .unwrap();
        let c = contract::Contract::extract(
            &e,
            e.entry("sample").unwrap(),
            contract::Limits::default(),
        )
        .unwrap();
        let a = run(&c);
        let b = run(&c);
        let realm = |s: &Session<'_>| {
            s.capture()
                .records
                .iter()
                .find_map(|r| {
                    if let Record::Meta(Part::TrustedState, d) = r {
                        Some(d[0])
                    } else {
                        None
                    }
                })
                .unwrap()
        };
        assert_ne!(realm(&a), realm(&b));
        assert_eq!(
            compare(&a, &b, ComparisonLimits::default()),
            Comparison::Equal
        );
    }
    #[test]
    fn two_truncated_views_and_a_comparison_budget_never_establish_equal() {
        let e =
            prepare_execution("fn demo()->bool{return true;}", AdmissionLimits::default()).unwrap();
        let c =
            contract::Contract::extract(&e, e.entry("demo").unwrap(), contract::Limits::default())
                .unwrap();
        let mut a = Session::new(
            &c,
            ExecutionLimits::default(),
            Limits {
                records: 1,
                ..Limits::default()
            },
        )
        .unwrap();
        let mut b = Session::new(
            &c,
            ExecutionLimits::default(),
            Limits {
                records: 1,
                ..Limits::default()
            },
        )
        .unwrap();
        a.advance().unwrap();
        b.advance().unwrap();
        assert!(matches!(
            compare(&a, &b, ComparisonLimits::default()),
            Comparison::Inconclusive(_)
        ));
        let a = run(&c);
        let b = run(&c);
        assert_eq!(
            compare(
                &a,
                &b,
                ComparisonLimits {
                    work: 1,
                    ..ComparisonLimits::default()
                }
            ),
            Comparison::Inconclusive(Incomplete::Work)
        );
        assert_eq!(
            a.primary().unwrap().unwrap(),
            &ExecutionResult::Value(RuntimeValue::Bool(true))
        );
    }
}

#[cfg(test)]
mod oracle_tests;

#[cfg(test)]
mod identity_tests;

#[cfg(test)]
mod repair_tests;
