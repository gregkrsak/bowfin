//! Independently check the typed trap path against live MIR operation identities,
//! the already independently checked nominal ledger, and chronological state.

use super::{
    accounted_machine_next::NextGate,
    accounted_trap_cut_ledger::{TrapCut, TrapCutLedger, TrapCutSite},
    compute_join_budget::Budget,
    plan::{NativePlanV1, PlanRole},
    trap_plan_codec::Token,
    trap_plan_paths::PathProof,
};
use crate::{
    ast::BinaryOp,
    execution::ExecutionError,
    hir::{ExprKind, ExprType, FunctionId},
};

const OPERATIONS: usize = 18;
const CUTS: usize = 52;
const ROWS: usize = 137;
const COLORS: usize = 16;
const SITES: usize = OPERATIONS * 2;

type Result<T> = std::result::Result<T, ExecutionError>;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 trap plan path correspondence")
}

fn require(predicate: bool) -> Result<()> {
    if predicate {
        Ok(())
    } else {
        Err(invalid())
    }
}

struct Read<'a, 'b, 'scope, 'attempt, 'request> {
    budget: &'b Budget<'scope, 'attempt, 'request>,
    rest: &'a [Token],
}

impl<'a> Read<'a, '_, '_, '_, '_> {
    fn take(&mut self) -> Result<Token> {
        self.budget.work(1)?;
        let (head, rest) = self.rest.split_first().ok_or_else(invalid)?;
        self.rest = rest;
        Ok(*head)
    }

    fn list(&mut self) -> Result<usize> {
        match self.take()? {
            Token::List(count) => Ok(usize::from(count)),
            _ => Err(invalid()),
        }
    }

    fn count(&mut self, expected: usize) -> Result<()> {
        require(self.list()? == expected)
    }

    fn atom(&mut self) -> Result<&'static str> {
        match self.take()? {
            Token::Atom(atom) => Ok(atom),
            _ => Err(invalid()),
        }
    }

    fn int(&mut self) -> Result<i128> {
        match self.take()? {
            Token::Int(value) => Ok(value),
            _ => Err(invalid()),
        }
    }

    fn number(&mut self) -> Result<usize> {
        usize::try_from(self.int()?).map_err(|_| invalid())
    }

    fn boolean(&mut self) -> Result<bool> {
        match self.take()? {
            Token::Bool(value) => Ok(value),
            _ => Err(invalid()),
        }
    }

    fn small_vec(&mut self) -> Result<[usize; 3]> {
        self.count(3)?;
        Ok([self.number()?, self.number()?, self.number()?])
    }

    fn finish(self) -> Result<()> {
        require(self.rest.is_empty())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Owner {
    work: usize,
    op: usize,
    activation: usize,
    parent: usize,
}

impl Owner {
    fn read(input: &mut Read<'_, '_, '_, '_, '_>) -> Result<Self> {
        Ok(Self {
            work: input.number()?,
            op: input.number()?,
            activation: input.number()?,
            parent: input.number()?,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Site {
    op: usize,
    ordinal: usize,
}

impl Site {
    fn read(input: &mut Read<'_, '_, '_, '_, '_>) -> Result<Self> {
        input.count(2)?;
        let site = Self {
            op: input.number()?,
            ordinal: input.number()?,
        };
        require(site.op < OPERATIONS && site.ordinal < 2)?;
        Ok(site)
    }

    fn index(self) -> usize {
        self.op * 2 + self.ordinal
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Hold {
    activation: usize,
    parent: usize,
    site: Site,
    work: usize,
}

impl Hold {
    fn read(input: &mut Read<'_, '_, '_, '_, '_>) -> Result<Self> {
        input.count(4)?;
        Ok(Self {
            activation: input.number()?,
            parent: input.number()?,
            site: Site::read(input)?,
            work: input.number()?,
        })
    }
}

#[derive(Clone, Copy)]
struct Frame {
    activation: usize,
    parent: usize,
    function: FunctionId,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Value {
    Scalar(&'static str, i128),
    Record([Option<i128>; 2]),
    Wide(&'static str, i128),
}

impl Value {
    fn read(input: &mut Read<'_, '_, '_, '_, '_>) -> Result<Self> {
        match input.list()? {
            2 => {
                let kind = input.atom()?;
                if kind == "State" {
                    input.count(2)?;
                    let mut fields = [None; 2];
                    for field in &mut fields {
                        *field = match input.take()? {
                            Token::Int(value) => Some(value),
                            Token::Null => None,
                            _ => return Err(invalid()),
                        };
                    }
                    Ok(Self::Record(fields))
                } else {
                    require(matches!(kind, "Word" | "Steps" | "Raw"))?;
                    Ok(Self::Scalar(kind, input.int()?))
                }
            }
            3 => {
                require(input.atom()? == "WideSigned")?;
                Ok(Self::Wide(input.atom()?, input.int()?))
            }
            _ => Err(invalid()),
        }
    }

    fn kind(self) -> Kind {
        match self {
            Self::Scalar(kind, _) => Kind::Simple(kind),
            Self::Record(_) => Kind::Simple("State"),
            Self::Wide(kind, _) => Kind::Wide(kind),
        }
    }

    fn scalar(self) -> Result<i128> {
        match self {
            Self::Scalar(_, number) => Ok(number),
            _ => Err(invalid()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Simple(&'static str),
    Wide(&'static str),
}

impl Kind {
    fn read(input: &mut Read<'_, '_, '_, '_, '_>) -> Result<Self> {
        match input.take()? {
            Token::Atom(atom) => Ok(Self::Simple(atom)),
            Token::List(2) => {
                require(input.atom()? == "WideSigned")?;
                Ok(Self::Wide(input.atom()?))
            }
            _ => Err(invalid()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Reserved,
    Partial,
    Available,
    Vacant,
    Transferred,
}

impl State {
    fn live(self) -> bool {
        matches!(self, Self::Reserved | Self::Partial | Self::Available)
    }

    fn atom(self) -> &'static str {
        match self {
            Self::Reserved => "Reserved",
            Self::Partial => "Partial",
            Self::Available => "Available",
            Self::Vacant => "Vacant",
            Self::Transferred => "Transferred",
        }
    }
}

#[derive(Clone, Copy)]
struct Slot {
    site: Site,
    activation: usize,
    generation: usize,
    state: State,
    mask: usize,
    value: Option<Value>,
    kind: Kind,
    lifecycle: usize,
    outbound: usize,
}

#[derive(Clone, Copy)]
struct SiteRecipe {
    kind: &'static str,
    color: usize,
}

#[derive(Clone, Copy)]
struct Replay {
    owners: [Option<Owner>; OPERATIONS],
    open: [Option<Owner>; OPERATIONS],
    frames: [Option<Frame>; 3],
    holds: [Option<Hold>; COLORS],
    recipes: [Option<SiteRecipe>; SITES],
    slots: [Option<Slot>; COLORS],
    seen: [bool; SITES],
    values: [Option<Value>; SITES],
    occurrence: usize,
    open_count: usize,
    frame_count: usize,
    activations: usize,
    completed: usize,
    reached: usize,
    reserves: usize,
    cuts: usize,
    frontiers: usize,
    depth_sites: usize,
    owner_local: [usize; OPERATIONS],
    noncarrier: usize,
    max_occupied: usize,
    max_lengths: [usize; 3],
    meters: [usize; 4],
    pending: Option<(usize, usize, usize)>,
    range_trap: bool,
}

impl Replay {
    fn new() -> Self {
        Self {
            owners: [None; OPERATIONS],
            open: [None; OPERATIONS],
            frames: [None; 3],
            holds: [None; COLORS],
            recipes: [None; SITES],
            slots: [None; COLORS],
            seen: [false; SITES],
            values: [None; SITES],
            occurrence: 0,
            open_count: 0,
            frame_count: 0,
            activations: 0,
            completed: 0,
            reached: 0,
            reserves: 0,
            cuts: 0,
            frontiers: 0,
            depth_sites: 0,
            owner_local: [0; OPERATIONS],
            noncarrier: 0,
            max_occupied: 0,
            max_lengths: [0; 3],
            meters: [0; 4],
            pending: None,
            range_trap: false,
        }
    }

    fn top(&self) -> Option<Owner> {
        self.open_count
            .checked_sub(1)
            .and_then(|index| self.open[index])
    }

    fn frame(&self) -> Option<Frame> {
        self.frame_count
            .checked_sub(1)
            .and_then(|index| self.frames[index])
    }

    fn recipe(&self, site: Site) -> Result<SiteRecipe> {
        self.recipes[site.index()].ok_or_else(invalid)
    }

    fn slot(&self, site: Site) -> Result<(usize, Slot)> {
        let color = self.recipe(site)?.color;
        let slot = self.slots[color].ok_or_else(invalid)?;
        require(slot.site == site)?;
        Ok((color, slot))
    }

    fn vacant(&self, color: usize) -> bool {
        self.holds[color].is_none() && !self.slots[color].is_some_and(|slot| slot.state.live())
    }

    fn read_sites(&mut self, input: &mut Read<'_, '_, '_, '_, '_>) -> Result<()> {
        let count = input.list()?;
        require(count <= SITES)?;
        let mut prior = None;
        for _ in 0..count {
            input.count(5)?;
            let site = Site::read(input)?;
            require(prior.map_or(true, |previous| previous < site))?;
            let role = input.atom()?;
            let _subject = input.number()?;
            let kind = input.atom()?;
            let color = input.number()?;
            require(
                color < COLORS
                    && matches!(kind, "Word" | "Steps" | "State" | "Raw")
                    && (role == "TrapOperand") == (site.ordinal == 1),
            )?;
            self.recipes[site.index()] = Some(SiteRecipe { kind, color });
            prior = Some(site);
        }
        Ok(())
    }

    fn new_owner(&mut self, owner: Owner, plan: &NativePlanV1<'_>) -> Result<()> {
        require(
            owner.work == self.occurrence + 1
                && owner.work <= OPERATIONS
                && owner.parent == self.top().map_or(0, |parent| parent.work)
                && self.open_count < OPERATIONS,
        )?;
        if let Some((parent, work, op)) = self.pending.take() {
            require((owner.parent, owner.work, owner.op) == (parent, work, op))?;
        } else if let Some(parent) = self.top() {
            require(plan.operations[parent.op].role == PlanRole::Entry)?;
            let operation = &plan.operations[owner.op];
            require(
                operation.function == plan.operations[parent.op].function
                    && matches!(operation.role, PlanRole::Statement | PlanRole::Terminator),
            )?;
        } else {
            require(owner.work == 1 && plan.operations[owner.op].function == plan.root)?;
        }
        self.owners[self.occurrence] = Some(owner);
        self.occurrence += 1;
        self.open[self.open_count] = Some(owner);
        self.open_count += 1;
        Ok(())
    }

    fn ancestor(&self, activation: usize) -> i128 {
        self.open[..self.open_count - 1]
            .iter()
            .rev()
            .flatten()
            .find(|owner| owner.activation == activation)
            .map_or(-1, |owner| owner.op as i128)
    }

    fn read_hold(&mut self, input: &mut Read<'_, '_, '_, '_, '_>, tag: &str) -> Result<()> {
        let hold = Hold::read(input)?;
        let color = self.recipe(hold.site)?.color;
        if tag == "Hold" {
            let frame = self.frame().ok_or_else(invalid)?;
            let call = self
                .owners
                .get(hold.work.checked_sub(1).ok_or_else(invalid)?)
                .copied()
                .flatten()
                .ok_or_else(invalid)?;
            require(
                self.vacant(color)
                    && (hold.activation, hold.parent) == (frame.activation, frame.parent)
                    && hold.site.op == call.op
                    && hold.parent == call.activation
                    && hold.site.ordinal == 0,
            )?;
            self.holds[color] = Some(hold);
        } else {
            require(self.holds[color].take() == Some(hold))?;
        }
        self.noncarrier += 1;
        Ok(())
    }

    fn reserve(&mut self, input: &mut Read<'_, '_, '_, '_, '_>) -> Result<()> {
        let site = Site::read(input)?;
        let activation = input.number()?;
        let generation = input.number()?;
        let kind = Kind::read(input)?;
        let recipe = self.recipe(site)?;
        let expected_kind = if site.ordinal == 1 {
            Kind::Wide(recipe.kind)
        } else {
            Kind::Simple(recipe.kind)
        };
        require(
            kind == expected_kind
                && generation == 1
                && !self.seen[site.index()]
                && self.vacant(recipe.color)
                && self.frames[..self.frame_count]
                    .iter()
                    .flatten()
                    .any(|frame| frame.activation == activation),
        )?;
        self.seen[site.index()] = true;
        self.reserves += 1;
        self.slots[recipe.color] = Some(Slot {
            site,
            activation,
            generation,
            state: State::Reserved,
            mask: 0,
            value: None,
            kind,
            lifecycle: 1,
            outbound: 0,
        });
        Ok(())
    }

    fn slot_update(
        &mut self,
        input: &mut Read<'_, '_, '_, '_, '_>,
        plan: &NativePlanV1<'_>,
        tag: &str,
    ) -> Result<()> {
        let site = Site::read(input)?;
        let (color, mut row) = self.slot(site)?;
        require(input.number()? == row.activation && input.number()? == row.generation)?;
        match tag {
            "Vacate" => {
                require(row.state == State::Available)?;
                row.state = State::Vacant;
                row.value = None;
            }
            "Available" => {
                require(matches!(row.state, State::Reserved | State::Partial))?;
                let mask = input.number()?;
                let value = Value::read(input)?;
                require(
                    mask == row.mask
                        && value.kind() == row.kind
                        && row.value.map_or(true, |current| current == value),
                )?;
                if let Some(expression) = &plan.operations[site.op].expression {
                    if let ExprKind::IntegerLiteral(expected)
                    | ExprKind::FormedRangeLiteral(expected) = expression.kind
                    {
                        require(value.scalar()? == i128::from(expected))?;
                    }
                }
                row.state = State::Available;
                row.value = Some(value);
            }
            "Partial" | "Mutation" => {
                require(
                    if tag == "Partial" {
                        matches!(row.state, State::Reserved | State::Partial)
                    } else {
                        row.state == State::Available
                    } && row.kind == Kind::Simple("State"),
                )?;
                let old_mask = input.number()?;
                let mask = input.number()?;
                let (_, source) = self.slot(Site::read(input)?)?;
                let field = input.number()?;
                let value = Value::read(input)?;
                require(
                    source.state == State::Available
                        && (field < 2)
                        && old_mask == row.mask
                        && mask == old_mask | (1 << field),
                )?;
                let mut fields = match row.value {
                    None => [None; 2],
                    Some(Value::Record(fields)) => fields,
                    _ => return Err(invalid()),
                };
                fields[field] = Some(source.value.ok_or_else(invalid)?.scalar()?);
                require(value == Value::Record(fields))?;
                row.mask = mask;
                row.value = Some(value);
                if tag == "Partial" {
                    row.state = State::Partial;
                }
            }
            _ => return Err(invalid()),
        }
        if tag != "Mutation" {
            row.lifecycle += 1;
        }
        require(row.lifecycle <= 5)?;
        self.slots[color] = Some(row);
        if row.state == State::Available {
            self.values[site.index()] = row.value;
        }
        Ok(())
    }

    fn transfer(&mut self, input: &mut Read<'_, '_, '_, '_, '_>, moving: bool) -> Result<()> {
        let (source_color, mut source) = self.slot(Site::read(input)?)?;
        let (target_color, mut target) = self.slot(Site::read(input)?)?;
        require(
            source_color != target_color
                && source.state == State::Available
                && target.state == State::Reserved
                && source.kind == target.kind
                && input.number()? == source.activation
                && input.number()? == source.generation
                && input.number()? == target.activation
                && input.number()? == target.generation
                && input.number()? == source.mask
                && Some(Value::read(input)?) == source.value,
        )?;
        source.lifecycle += 1;
        source.outbound += 1;
        target.lifecycle += 1;
        require(source.lifecycle <= 5 && target.lifecycle <= 5 && source.outbound <= 2)?;
        if moving {
            source.state = State::Transferred;
        }
        target.state = State::Available;
        target.value = source.value;
        target.mask = source.mask;
        self.values[target.site.index()] = target.value;
        self.slots[source_color] = Some(source);
        self.slots[target_color] = Some(target);
        Ok(())
    }

    fn live_snapshot(&self, input: &mut Read<'_, '_, '_, '_, '_>) -> Result<()> {
        let count = input.list()?;
        let mut found = 0;
        let mut previous = None;
        for _ in 0..count {
            input.count(2)?;
            let site = Site::read(input)?;
            require(previous.map_or(true, |previous| previous < site))?;
            let (_, slot) = self.slot(site)?;
            require(slot.state.live())?;
            input.count(5)?;
            require(
                input.number()? == slot.activation
                    && input.number()? == slot.generation
                    && input.atom()? == slot.state.atom()
                    && input.number()? == slot.mask,
            )?;
            if let Some(value) = slot.value {
                require(Value::read(input)? == value)?;
            } else {
                require(matches!(input.take()?, Token::Null))?;
            }
            found += 1;
            previous = Some(site);
        }
        input.budget.work(COLORS)?;
        require(
            found
                == self
                    .slots
                    .iter()
                    .flatten()
                    .filter(|slot| slot.state.live())
                    .count(),
        )
    }

    fn objective(&self, plan: &NativePlanV1<'_>, op: usize) -> Result<i128> {
        let operation = plan.operations.get(op).ok_or_else(invalid)?;
        let expression = operation.expression.as_ref().ok_or_else(invalid)?;
        require(matches!(
            expression.kind,
            ExprKind::Binary {
                op: BinaryOp::Subtract,
                ..
            }
        ))?;
        let (ExprType::Range(range), &[left, right]) =
            (expression.ty, operation.children.as_slice())
        else {
            return Err(invalid());
        };
        let [left, right] = [left, right].map(|child| {
            self.values
                .get(child * 2)
                .copied()
                .flatten()
                .ok_or_else(invalid)
        });
        let result = left?
            .scalar()?
            .checked_sub(right?.scalar()?)
            .ok_or_else(invalid)?;
        let declared = plan
            .executable
            .program
            .ranges()
            .get(range.0)
            .ok_or_else(invalid)?;
        require(result < i128::from(declared.min) || result > i128::from(declared.max))?;
        Ok(result)
    }
}

fn meter_and_site(cut: &TrapCut) -> Result<(usize, &'static str)> {
    use TrapCutSite as S;
    Ok(match (cut.kind, cut.site) {
        (NextGate::Fuel, S::Fuel) => (1, "ChargeFuel"),
        (NextGate::CallDepth, S::Depth) => (2, "CallDepth"),
        (NextGate::ExpressionDepth, S::Depth) => (3, "ExpressionDepth"),
        (NextGate::Storage, site) => (
            4,
            match site {
                S::ReserveFrame => "ReserveFrame",
                S::RootDriveGrowth => "RootDriveGrowth",
                S::ReserveLocal => "ReserveLocal",
                S::LetCommitGrowth => "LetCommitGrowth",
                S::LetOperandGrowth => "LetInitializerGrowth",
                S::ReturnOperandGrowth => "ReturnOperandGrowth",
                S::RecordRightGrowth => "RecordSecondChildGrowth",
                S::RecordLeftGrowth => "RecordFirstChildGrowth",
                S::ReserveRecordFields => "ReserveRecordFields",
                S::ValuePublication => "ValuePublication",
                S::RecordPublication => "RecordPublication",
                S::ReturnPublication => "ReturnPublication",
                S::LetPublication => "LetPublication",
                S::LookupFieldOwner => "LookupFieldOwner",
                S::Fuel | S::Depth => return Err(invalid()),
            },
        ),
        _ => return Err(invalid()),
    })
}

#[derive(Clone, Copy)]
struct Cut {
    ordinal: usize,
    meter: usize,
    site: &'static str,
    before: usize,
    after: usize,
}

impl Cut {
    fn read(
        input: &mut Read<'_, '_, '_, '_, '_>,
        owner: Owner,
        index: usize,
        plan: &NativePlanV1<'_>,
        ledger: &TrapCutLedger,
    ) -> Result<(Self, [usize; 3])> {
        let expected = ledger.rows.get(index).ok_or_else(invalid)?;
        let (meter, site) = meter_and_site(expected)?;
        let owner_op = &plan.operations[owner.op];
        let cut = Self {
            ordinal: input.number()?,
            meter: input.number()?,
            site: input.atom()?,
            before: input.number()?,
            after: input.number()?,
        };
        require(
            (cut.ordinal, cut.meter, cut.site) == (index, meter, site)
                && cut.before as u64 == expected.before
                && cut.after as u64 == expected.prospective
                && owner.work == expected.ordinal as usize + 1
                && owner.op == expected.operation as usize
                && input.number()? == owner_op.function.0
                && input.number()? == owner_op.origin.start
                && input.number()? == owner_op.origin.end,
        )?;
        let lengths = input.small_vec()?;
        let mut maximum = lengths;
        let capacities = input.small_vec()?;
        require(lengths.into_iter().zip(capacities).all(|(n, cap)| n <= cap))?;
        let frame_slots = input.list()?;
        require(frame_slots == lengths[0] && frame_slots <= 2)?;
        for _ in 0..frame_slots {
            require(input.number()? <= 1)?;
        }
        let stored = input.number()?;
        let components = input.list()?;
        require(components <= 2)?;
        let mut increase = 0usize;
        for _ in 0..components {
            input.count(6)?;
            let (unit, vector) = match input.atom()? {
                "Frames" => (88, Some(0)),
                "Tasks" => (136, Some(1)),
                "Values" => (48, Some(2)),
                "FrameSlots" => (64, None),
                "PublicRecordFields" | "InitializedLocalRecordFields" => (24, None),
                _ => return Err(invalid()),
            };
            let old_length = input.number()?;
            let old_cap = input.number()?;
            let new_length = input.number()?;
            let new_cap = input.number()?;
            require(
                old_length <= old_cap
                    && new_length <= new_cap
                    && old_cap <= new_cap
                    && input.number()? == unit,
            )?;
            if let Some(vector) = vector {
                require(old_length == lengths[vector] && old_cap == capacities[vector])?;
                maximum[vector] = maximum[vector].max(new_length);
            }
            let delta = (new_cap - old_cap).checked_mul(unit).ok_or_else(invalid)?;
            increase = increase.checked_add(delta).ok_or_else(invalid)?;
        }
        require(if cut.meter == 4 {
            cut.before == stored
                && cut.after.checked_sub(cut.before) == Some(increase)
                && (components == 0) == (cut.site == "LookupFieldOwner")
        } else {
            components == 0 && cut.before.checked_add(1) == Some(cut.after)
        })?;
        Ok((cut, maximum))
    }
}

impl Replay {
    fn header(&self, input: &mut Read<'_, '_, '_, '_, '_>) -> Result<()> {
        for index in [0, 3, 1, 2] {
            require(input.number()? == self.meters[index])?;
        }
        Ok(())
    }

    fn stop(
        &mut self,
        input: &mut Read<'_, '_, '_, '_, '_>,
        owner: Owner,
        position: usize,
        cut: Cut,
        ledger: &TrapCutLedger,
    ) -> Result<()> {
        let threshold = cut.after.checked_sub(1).ok_or_else(invalid)?;
        let mut blocker = -1;
        for (index, row) in ledger.rows[..cut.ordinal].iter().enumerate() {
            input.budget.work(1)?;
            if meter_and_site(row)?.0 == cut.meter && row.prospective > threshold as u64 {
                blocker = index as i128;
                break;
            }
        }
        let reachable = threshold != 0 && blocker == -1;
        self.frontiers += usize::from(reachable);

        input.count(9)?;
        require(
            input.number()? == cut.ordinal
                && input.number()? == position
                && input.number()? == threshold
                && input.boolean()? == reachable
                && input.int()? == blocker,
        )?;
        input.count(self.open_count)?;
        for work in self.open[..self.open_count].iter().rev() {
            input.count(4)?;
            require(work.ok_or_else(invalid)? == Owner::read(input)?)?;
        }
        input.budget.work(COLORS)?;
        input.count(self.holds.iter().flatten().count())?;
        let mut hold_after_leave = [None; 3];
        for (index, frame) in self.frames[..self.frame_count].iter().enumerate().rev() {
            let frame = frame.ok_or_else(invalid)?;
            input.budget.work(COLORS)?;
            let hold = self
                .holds
                .iter()
                .flatten()
                .find(|hold| hold.activation == frame.activation);
            if let Some(hold) = hold {
                require(*hold == Hold::read(input)?)?;
                hold_after_leave[index] = Some(*hold);
            }
        }
        self.live_snapshot(input)?;
        let releases = hold_after_leave.iter().flatten().count();
        input.count(2 + self.frame_count + releases)?;
        input.count(10)?;
        require(
            input.atom()? == "LimitStop"
                && Owner::read(input)? == owner
                && input.number()? == cut.meter
                && input.atom()? == cut.site
                && input.number()? == cut.ordinal
                && input.number()? == cut.before
                && input.number()? == cut.after,
        )?;
        for (index, frame) in self.frames[..self.frame_count].iter().enumerate().rev() {
            let frame = frame.ok_or_else(invalid)?;
            input.budget.work(self.open_count)?;
            input.count(9)?;
            require(
                input.atom()? == "Leave"
                    && Owner::read(input)? == owner
                    && input.number()? == frame.activation
                    && input.number()? == frame.parent
                    && input.atom()? == "Limit"
                    && input.int()? == self.ancestor(frame.activation),
            )?;
            if let Some(hold) = hold_after_leave[index] {
                input.count(6)?;
                require(
                    input.atom()? == "AbandonHold"
                        && Owner::read(input)? == owner
                        && Hold::read(input)? == hold,
                )?;
            }
        }
        input.count(10)?;
        require(
            input.atom()? == "Terminal" && Owner::read(input)? == owner && input.atom()? == "Limit",
        )?;
        self.header(input)
    }

    fn enter(
        &mut self,
        input: &mut Read<'_, '_, '_, '_, '_>,
        plan: &NativePlanV1<'_>,
        owner: Owner,
    ) -> Result<()> {
        let activation = input.number()?;
        let parent = input.number()?;
        let call = input.int()?;
        let arguments = input.number()?;
        let operation = &plan.operations[owner.op];
        require(
            activation == owner.activation
                && activation == self.activations + 1
                && plan.operations[owner.op].role == PlanRole::Entry
                && parent == self.frame().map_or(0, |frame| frame.activation)
                && self.frame_count < self.frames.len(),
        )?;
        if let Some(caller) = owner
            .parent
            .checked_sub(1)
            .and_then(|index| self.owners[index])
        {
            let expr = plan.operations[caller.op]
                .expression
                .as_ref()
                .ok_or_else(invalid)?;
            let ExprKind::Call {
                function,
                arguments: children,
            } = &expr.kind
            else {
                return Err(invalid());
            };
            require(
                call == caller.op as i128
                    && operation.function == *function
                    && arguments == children.len()
                    && caller.activation == parent,
            )?;
        } else {
            require(
                call == -1 && parent == 0 && arguments == 0 && operation.function == plan.root,
            )?;
        }
        self.frames[self.frame_count] = Some(Frame {
            activation,
            parent,
            function: operation.function,
        });
        self.frame_count += 1;
        self.activations += 1;
        Ok(())
    }

    fn leave(
        &mut self,
        input: &mut Read<'_, '_, '_, '_, '_>,
        plan: &NativePlanV1<'_>,
        owner: Owner,
        width: usize,
    ) -> Result<()> {
        let frame = self.frame().ok_or_else(invalid)?;
        require(input.number()? == frame.activation && input.number()? == frame.parent)?;
        let cause = input.atom()?;
        let next = input.int()?;
        if cause == "Return" {
            require(
                width == 10
                    && plan.operations[owner.op].role == PlanRole::Terminator
                    && frame.function == plan.operations[owner.op].function,
            )?;
            let delivery = Site::read(input)?;
            require(
                delivery.op as i128 == next && self.slot(delivery)?.1.state == State::Available,
            )?;
        } else {
            input.budget.work(self.open_count)?;
            require(
                width == 9
                    && cause == "Trap"
                    && self.range_trap
                    && next == self.ancestor(frame.activation),
            )?;
        }
        self.frame_count -= 1;
        self.frames[self.frame_count] = None;
        Ok(())
    }
}

fn term_name(role: PlanRole) -> &'static str {
    match role {
        PlanRole::Entry => "Entry",
        PlanRole::Statement => "Statement",
        PlanRole::Terminator => "Terminator",
        PlanRole::Expression => "Expression",
    }
}

fn known_width(tag: &str) -> Option<usize> {
    Some(match tag {
        "Cut" => 18,
        "Reached" => 7,
        "Suspend" => 8,
        "Complete" => 5,
        "Enter" => 9,
        "Hold" | "ConvertHold" | "AbandonHold" => 6,
        "Reserve" => 9,
        "RangeTrap" => 8,
        "Available" => 10,
        "Partial" | "Mutation" => 13,
        "Vacate" => 8,
        "Copy" | "Move" => 13,
        "Terminal" => 10,
        _ => return None,
    })
}

fn tree<'a>(input: &mut Read<'a, '_, '_, '_, '_>, depth: usize) -> Result<&'a [Token]> {
    require(depth < 20)?;
    let all = input.rest;
    match input.take()? {
        Token::List(n) => {
            for _ in 0..n {
                tree(input, depth + 1)?;
            }
        }
        Token::Map(n) => {
            for _ in 0..n {
                require(matches!(input.take()?, Token::Key(_)))?;
                tree(input, depth + 1)?;
            }
        }
        Token::Key(_) => return Err(invalid()),
        _ => {}
    }
    Ok(&all[..all.len() - input.rest.len()])
}

struct Witness<'a> {
    occupancy: &'a [Token],
    physical: &'a [Token],
    final_rows: &'a [Token],
    outcome: &'a [Token],
    frontiers: &'a [Token],
    maxima: &'a [Token],
    high: &'a [Token],
}

fn witness<'a>(input: &mut Read<'a, '_, '_, '_, '_>, proof: &PathProof<'_>) -> Result<Witness<'a>> {
    input.count(1)?;
    require(matches!(input.take()?, Token::Map(12)))?;
    let mut witness = Witness {
        occupancy: &[],
        physical: &[],
        final_rows: &[],
        outcome: &[],
        frontiers: &[],
        maxima: &[],
        high: &[],
    };
    for _ in 0..12 {
        let Token::Key(key) = input.take()? else {
            return Err(invalid());
        };
        let data = tree(input, 0)?;
        match key {
            "kind" => require(data == [Token::Int(0)])?,
            "rows" => {
                input.budget.work(data.len())?;
                require(data == proof.rows.as_slice())?;
            }
            "stops" => {
                input.budget.work(data.len())?;
                require(data == proof.stops.as_slice())?;
            }
            "enqueues" | "selections" => require(matches!(data.first(), Some(Token::List(_))))?,
            "max_occupied" => witness.occupancy = data,
            "physical_activations" => witness.physical = data,
            "final_rows" => witness.final_rows = data,
            "outcome" => witness.outcome = data,
            "frontiers" => witness.frontiers = data,
            "maxima" => witness.maxima = data,
            "logical_storage_high_water" => witness.high = data,
            _ => return Err(invalid()),
        }
    }
    Ok(witness)
}

fn task_at(
    input: &mut Read<'_, '_, '_, '_, '_>,
    plan: &NativePlanV1<'_>,
    owner: Owner,
) -> Result<()> {
    let op = &plan.operations[owner.op];
    require(term_name(op.role) == input.atom()?)?;
    input.count(op.children.len())?;
    for child in &op.children {
        require(input.number()? == *child)?;
    }
    Ok(())
}

fn final_rows(replay: &Replay, input: &mut Read<'_, '_, '_, '_, '_>) -> Result<()> {
    input.budget.work(COLORS)?;
    input.count(replay.slots.iter().flatten().count())?;
    for (color, slot) in replay.slots.iter().enumerate() {
        let Some(slot) = slot else { continue };
        input.count(10)?;
        require(
            input.number()? == color
                && Site::read(input)? == slot.site
                && input.atom()? == slot.state.atom()
                && input.number()? == slot.activation
                && input.number()? == slot.generation
                && input.number()? == slot.mask,
        )?;
        if let Some(value) = slot.value {
            require(Value::read(input)? == value)?;
        } else {
            require(matches!(input.take()?, Token::Null))?;
        }
        require(
            Kind::read(input)? == slot.kind
                && input.number()? == slot.lifecycle
                && input.number()? == slot.outbound,
        )?;
    }
    Ok(())
}

fn read<'a, 'b, 's, 'p, 'r>(
    budget: &'b Budget<'s, 'p, 'r>,
    rest: &'a [Token],
) -> Read<'a, 'b, 's, 'p, 'r> {
    Read { budget, rest }
}

pub(super) fn validate(
    budget: &Budget<'_, '_, '_>,
    plan: &NativePlanV1<'_>,
    ledger: &TrapCutLedger,
    proof: &PathProof<'_>,
) -> Result<()> {
    budget.work(1)?;
    require(
        plan.root == FunctionId(3)
            && plan.operations.len() == OPERATIONS
            && ledger.rows.len() == CUTS,
    )?;
    let mut path_tokens = read(budget, proof.paths.as_slice());
    let witness = witness(&mut path_tokens, proof)?;
    path_tokens.finish()?;
    let mut rows = read(budget, proof.rows.as_slice());
    let mut stops = read(budget, proof.stops.as_slice());
    let mut depth = read(budget, proof.depth_sites.as_slice());
    let mut sites = read(budget, proof.sites.as_slice());
    let mut physical = read(budget, witness.physical);
    let mut replay = budget.boxed(Replay::new())?;
    replay.read_sites(&mut sites)?;
    sites.finish()?;
    rows.count(ROWS)?;
    stops.count(CUTS)?;
    physical.count(ROWS)?;
    let depth_count = depth.list()?;
    let mut last_cut = None;
    let mut terminal = None;
    let mut result = None;
    for position in 0..ROWS {
        budget.work(1)?;
        let width = rows.list()?;
        let tag = rows.atom()?;
        let owner = Owner::read(&mut rows)?;
        require(owner.op < OPERATIONS && owner.activation != 0)?;
        let owner_index = owner.work.checked_sub(1).ok_or_else(invalid)?;
        if tag == "Cut" && owner.work == replay.occurrence + 1 {
            replay.new_owner(owner, plan)?;
        }
        require(replay.top() == Some(owner))?;
        require(tag == "Leave" || Some(width) == known_width(tag))?;

        let private = matches!(tag, "Hold" | "ConvertHold" | "AbandonHold");
        budget.work(replay.frame_count)?;
        let actor = if private {
            None
        } else if tag == "Leave" {
            Some(replay.frame().ok_or_else(invalid)?.parent)
        } else if tag == "Enter" {
            Some(replay.frame().map_or(0, |frame| frame.activation))
        } else if owner.activation <= replay.activations {
            Some(owner.activation)
        } else {
            Some(replay.frame().map_or(0, |frame| frame.activation))
        };
        require(physical.take()? == actor.map_or(Token::Null, |act| Token::Int(act as i128)))?;

        match tag {
            "Cut" => {
                let index = replay.cuts;
                let (cut, lengths) = Cut::read(&mut rows, owner, index, plan, ledger)?;
                for (maximum, length) in replay.max_lengths.iter_mut().zip(lengths) {
                    *maximum = (*maximum).max(length);
                }
                if cut.meter == 1 {
                    require(
                        cut.before == replay.meters[0] && replay.owner_local[owner_index] == 0,
                    )?;
                }
                if cut.meter == 4 {
                    replay.meters[3] = replay.meters[3].max(cut.after);
                }
                if cut.meter == 2 || cut.meter == 3 {
                    depth.count(5)?;
                    require(
                        depth.number()? == 0
                            && depth.number()? == owner.op
                            && depth.number()? == replay.owner_local[owner_index]
                            && depth.number()? == cut.meter
                            && depth.number()? == if cut.meter == 2 { 84 } else { 92 },
                    )?;
                    replay.depth_sites += 1;
                }
                replay.stop(&mut stops, owner, position, cut, ledger)?;
                let meter_index = cut.meter - 1;
                replay.meters[meter_index] = replay.meters[meter_index].max(cut.after);
                replay.cuts += 1;
                last_cut = Some((position, owner, cut.site));
            }
            "Reached" => {
                require(replay.owner_local[owner_index] == 1)?;
                task_at(&mut rows, plan, owner)?;
                replay.reached += 1;
            }
            "Suspend" => {
                let work = rows.number()?;
                let op = rows.number()?;
                let reason = rows.atom()?;
                require(
                    work == replay.occurrence + 1 && op < OPERATIONS && replay.pending.is_none(),
                )?;
                let original = &plan.operations[owner.op];
                if reason == "Call" {
                    let expression = original.expression.as_ref().ok_or_else(invalid)?;
                    let ExprKind::Call { function, .. } = &expression.kind else {
                        return Err(invalid());
                    };
                    require(
                        plan.operations[op].function == *function
                            && plan.operations[op].role == PlanRole::Entry,
                    )?;
                } else {
                    budget.work(original.children.len())?;
                    require(original.children.contains(&op))?;
                }
                replay.pending = Some((owner.work, work, op));
            }
            "Complete" => {
                replay.open_count -= 1;
                let index = replay.open_count;
                replay.open[index] = None;
                replay.completed += 1;
            }
            "Enter" => replay.enter(&mut rows, plan, owner)?,
            "Leave" => replay.leave(&mut rows, plan, owner, width)?,
            "Hold" | "ConvertHold" | "AbandonHold" => replay.read_hold(&mut rows, tag)?,
            "Reserve" => replay.reserve(&mut rows)?,
            "Available" | "Vacate" | "Partial" | "Mutation" => {
                if tag == "Mutation" {
                    require(last_cut == Some((position - 1, owner, "LookupFieldOwner")))?;
                }
                replay.slot_update(&mut rows, plan, tag)?;
            }
            "Copy" | "Move" => replay.transfer(&mut rows, tag == "Move")?,
            "RangeTrap" => {
                let site = Site::read(&mut rows)?;
                let nominal = rows.atom()?;
                let computed = rows.int()?;
                require(
                    site.op == owner.op
                        && site.ordinal == 1
                        && result.is_none()
                        && replay.slot(site)?.1.value == Some(Value::Wide(nominal, computed))
                        && computed == replay.objective(plan, owner.op)?,
                )?;
                result = Some((owner.op, nominal, computed));
                replay.range_trap = true;
            }
            "Terminal" => {
                require(rows.atom()? == "Trap" && position == ROWS - 1 && replay.range_trap)?;
                replay.header(&mut rows)?;
                terminal = Some(owner);
            }
            _ => return Err(invalid()),
        }
        if !private {
            replay.owner_local[owner_index] += 1;
        }
        budget.work(COLORS)?;
        let occupied = replay
            .slots
            .iter()
            .flatten()
            .filter(|slot| slot.state.live())
            .count()
            + replay.holds.iter().flatten().count();
        replay.max_occupied = replay.max_occupied.max(occupied);
    }
    rows.finish()?;
    stops.finish()?;
    depth.finish()?;
    physical.finish()?;
    budget.work(COLORS)?;
    require(
        terminal.is_some()
            && replay.pending.is_none()
            && replay.frame_count == 0
            && replay.holds.iter().all(Option::is_none)
            && replay.reached == OPERATIONS
            && replay.completed == 12
            && replay.reserves == 11
            && replay.cuts == CUTS
            && replay.depth_sites == depth_count,
    )?;
    let [frames, tasks, values] = replay.max_lengths;
    let maxima = [
        frames,
        tasks,
        values,
        replay.max_occupied,
        ROWS - replay.noncarrier,
        replay.meters[1],
        replay.meters[2],
        0,
    ];
    require(maxima == proof.maxima)?;
    let mut maximum = read(budget, witness.maxima);
    maximum.count(maxima.len())?;
    for value in maxima {
        require(maximum.number()? == value)?;
    }
    maximum.finish()?;
    require(
        witness.occupancy == [Token::Int(replay.max_occupied as i128)]
            && witness.frontiers == [Token::Int(replay.frontiers as i128)]
            && witness.high == [Token::Int(replay.meters[3] as i128)],
    )?;
    let (op, nominal, computed) = result.ok_or_else(invalid)?;
    require(
        witness.outcome
            == [
                Token::List(4),
                Token::Atom("RangeTrap"),
                Token::Int(op as i128),
                Token::Atom(nominal),
                Token::Int(computed),
            ],
    )?;
    let mut final_tokens = read(budget, witness.final_rows);
    final_rows(&replay, &mut final_tokens)?;
    final_tokens.finish()
}
