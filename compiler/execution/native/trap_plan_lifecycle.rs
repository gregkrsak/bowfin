//! Trap-only path bindings projected from live source walks and approved MIR.
//!
//! No encoded candidate can enter this interface. Its input is the current
//! construction/validation walk under the retained original attempt.

use super::{
    carrier::{EVENT_CAPACITY, SLOT_CAPACITY},
    compute_join_budget::{Budget, Buffer},
    plan::{NativePlanV1, PlanRole, ReachRelationship},
    trap_plan_codec::Token,
};
use crate::{execution::ExecutionError, hir::FunctionId};

const NO_OPERATION: u32 = u32::MAX;
const MAX_OPERATIONS: usize = 64;
const MAX_ROWS: usize = 256;
const MAX_CUTS: usize = 128;

type Result<T> = std::result::Result<T, ExecutionError>;
type Tokens<'a> = Buffer<'a, Token>;

fn invalid() -> ExecutionError {
    ExecutionError::integrity("N1 trap lifecycle proof")
}

fn require(holds: bool) -> Result<()> {
    if holds {
        Ok(())
    } else {
        Err(invalid())
    }
}

struct Cursor<'a, 'b, 'scope, 'attempt, 'request> {
    remaining: &'a [Token],
    budget: &'b Budget<'scope, 'attempt, 'request>,
}

impl<'a, 'b, 'scope, 'attempt, 'request> Cursor<'a, 'b, 'scope, 'attempt, 'request> {
    fn new(input: &'a [Token], budget: &'b Budget<'scope, 'attempt, 'request>) -> Self {
        Self {
            remaining: input,
            budget,
        }
    }

    fn next(&mut self) -> Result<Token> {
        self.budget.work(1)?;
        let (&token, rest) = self.remaining.split_first().ok_or_else(invalid)?;
        self.remaining = rest;
        Ok(token)
    }

    fn list(&mut self) -> Result<usize> {
        match self.next()? {
            Token::List(length) => Ok(usize::from(length)),
            _ => Err(invalid()),
        }
    }

    fn atom(&mut self) -> Result<&'static str> {
        match self.next()? {
            Token::Atom(value) => Ok(value),
            _ => Err(invalid()),
        }
    }

    fn int(&mut self) -> Result<i128> {
        match self.next()? {
            Token::Int(value) => Ok(value),
            _ => Err(invalid()),
        }
    }

    fn u32(&mut self) -> Result<u32> {
        u32::try_from(self.int()?).map_err(|_| invalid())
    }

    fn usize(&mut self) -> Result<usize> {
        usize::try_from(self.int()?).map_err(|_| invalid())
    }

    fn boolean(&mut self) -> Result<bool> {
        match self.next()? {
            Token::Bool(value) => Ok(value),
            _ => Err(invalid()),
        }
    }

    fn optional_operation(&mut self) -> Result<u32> {
        match self.int()? {
            -1 => Ok(NO_OPERATION),
            value => u32::try_from(value).map_err(|_| invalid()),
        }
    }

    fn end(&self) -> Result<()> {
        require(self.remaining.is_empty())
    }

    fn consume(&mut self, depth: u8) -> Result<()> {
        require(depth <= 20)?;
        match self.next()? {
            Token::List(length) => {
                for _ in 0..length {
                    self.consume(depth + 1)?;
                }
            }
            Token::Map(length) => {
                for _ in 0..length {
                    require(matches!(self.next()?, Token::Key(_)))?;
                    self.consume(depth + 1)?;
                }
            }
            Token::Key(_) => return Err(invalid()),
            _ => {}
        }
        Ok(())
    }

    fn subtree(&mut self) -> Result<&'a [Token]> {
        let before = self.remaining;
        self.consume(0)?;
        Ok(&before[..before.len() - self.remaining.len()])
    }

    fn site(&mut self) -> Result<Site> {
        require(self.list()? == 2)?;
        let operation = self.usize()?;
        let index = self.usize()?;
        require(operation < MAX_OPERATIONS && index < 2)?;
        Ok(Site { operation, index })
    }
}

fn list(out: &mut Tokens<'_>, len: usize) -> Result<()> {
    out.push(Token::List(u16::try_from(len).map_err(|_| invalid())?))
}

fn uint(out: &mut Tokens<'_>, value: u64) -> Result<()> {
    out.push(Token::Int(i128::from(value)))
}

fn integers(out: &mut Tokens<'_>, values: &[u64]) -> Result<()> {
    list(out, values.len())?;
    for &value in values {
        uint(out, value)?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Site {
    operation: usize,
    index: usize,
}

impl Site {
    fn key(self) -> usize {
        self.operation * 2 + self.index
    }

    fn emit(self, out: &mut Tokens<'_>) -> Result<()> {
        integers(out, &[self.operation as u64, self.index as u64])
    }
}

#[derive(Clone, Copy)]
struct Slot {
    site: Site,
    owner: u64,
    role: u64,
    subject: u64,
    kind: u64,
    nominal: u64,
    color: u64,
}

fn range(plan: &NativePlanV1<'_>, name: &str, budget: &Budget<'_, '_, '_>) -> Result<u64> {
    for range in plan.executable.program.ranges() {
        budget.work(name.len().min(range.name.len()) + 1)?;
        if range.name == name {
            return u64::try_from(range.id.0).map_err(|_| invalid());
        }
    }
    Err(invalid())
}

fn record(plan: &NativePlanV1<'_>, name: &str, budget: &Budget<'_, '_, '_>) -> Result<u64> {
    for record in plan.executable.program.records() {
        budget.work(name.len().min(record.name.len()) + 1)?;
        if record.name == name {
            let id = u32::try_from(record.id.0).map_err(|_| invalid())?;
            require(id < 0x8000_0000)?;
            return Ok(u64::from(id | 0x8000_0000));
        }
    }
    Err(invalid())
}

fn site_table<'a>(
    plan: &NativePlanV1<'_>,
    budget: &'a Budget<'_, '_, '_>,
    input: &[Token],
) -> Result<Buffer<'a, Slot>> {
    let mut cursor = Cursor::new(input, budget);
    let count = cursor.list()?;
    require(count <= MAX_OPERATIONS * 2)?;
    let mut sites = budget.buffer(count)?;
    let mut previous = None;
    for _ in 0..count {
        require(cursor.list()? == 5)?;
        let site = cursor.site()?;
        require(previous.map_or(true, |key| site.key() > key))?;
        previous = Some(site.key());
        let role = match cursor.atom()? {
            "Parameter" => 1,
            "Local" => 2,
            "Expression" => 3,
            "RecordBuild" => 4,
            "CallArgument" => 5,
            "CallResult" => 6,
            "ReturnDelivery" => 7,
            "TrapOperand" => 8,
            "ControlValue" => 9,
            _ => return Err(invalid()),
        };
        let subject = u64::from(cursor.u32()?);
        let (kind, nominal) = match cursor.atom()? {
            "Raw" => (2, 0xffff_fffd),
            "State" => (3, record(plan, "State", budget)?),
            "Bool" => (1, 0xffff_fffe),
            name => (if role == 8 { 4 } else { 2 }, range(plan, name, budget)?),
        };
        let color = u64::from(cursor.u32()?);
        require(color < SLOT_CAPACITY as u64)?;
        let operation = plan.operations.get(site.operation).ok_or_else(invalid)?;
        sites.push(Slot {
            site,
            owner: operation.function.0 as u64,
            role,
            subject,
            kind,
            nominal,
            color,
        })?;
    }
    cursor.end()?;
    Ok(sites)
}

#[derive(Clone, Copy)]
struct Row<'a> {
    kind: &'static str,
    work: u32,
    operation: u32,
    parent: u32,
    fields: &'a [Token],
}

fn row<'a>(input: &'a [Token], budget: &Budget<'_, '_, '_>) -> Result<Row<'a>> {
    let mut cursor = Cursor::new(input, budget);
    require(cursor.list()? >= 5)?;
    let kind = cursor.atom()?;
    let work = cursor.u32()?;
    let operation = cursor.u32()?;
    cursor.u32()?;
    let parent = cursor.u32()?;
    Ok(Row {
        kind,
        work,
        operation,
        parent,
        fields: cursor.remaining,
    })
}

fn noncarrier(kind: &str) -> bool {
    matches!(kind, "Hold" | "ConvertHold" | "AbandonHold")
}

fn rows<'a, 'b>(input: &'a [Token], budget: &'b Budget<'_, '_, '_>) -> Result<Buffer<'b, Row<'a>>> {
    let mut cursor = Cursor::new(input, budget);
    let count = cursor.list()?;
    require(count <= MAX_ROWS)?;
    let mut output = budget.buffer(count)?;
    for _ in 0..count {
        output.push(row(cursor.subtree()?, budget)?)?;
    }
    cursor.end()?;
    Ok(output)
}

#[derive(Clone, Copy)]
struct Cut {
    ordinal: usize,
    row: usize,
    meter: usize,
    prospective: u32,
    preceding_carrier: u64,
    preceding_fuel: u32,
    high_water: u32,
    previous_maximum: u32,
}

fn cuts<'b>(
    rows: &[Row<'_>],
    budget: &'b Budget<'_, '_, '_>,
) -> Result<(Buffer<'b, Cut>, [u32; 4])> {
    let mut cuts = budget.buffer(MAX_CUTS)?;
    let mut maximum = [1_u32; 4];
    let mut fuel = 0;
    let mut storage = 0;
    let mut carrier = 0;
    for (index, row) in rows.iter().enumerate() {
        budget.work(1)?;
        if row.kind == "Cut" {
            let mut fields = Cursor::new(row.fields, budget);
            let ordinal = fields.usize()?;
            let meter = fields.usize()?.checked_sub(1).ok_or_else(invalid)?;
            fields.atom()?;
            let current = fields.u32()?;
            let prospective = fields.u32()?;
            require(ordinal == cuts.len() && meter < 4 && prospective >= current)?;
            if meter == 3 {
                storage = storage.max(prospective);
            }
            cuts.push(Cut {
                ordinal,
                row: index,
                meter,
                prospective,
                preceding_carrier: carrier,
                preceding_fuel: fuel,
                high_water: storage,
                previous_maximum: maximum[meter],
            })?;
            if meter == 0 {
                require(
                    current == fuel && prospective == fuel.checked_add(1).ok_or_else(invalid)?,
                )?;
                fuel = prospective;
            }
            maximum[meter] = maximum[meter].max(prospective);
        }
        if !noncarrier(row.kind) {
            carrier += 1;
        }
    }
    Ok((cuts, maximum))
}

fn find_slot(sites: &[Slot], site: Site, budget: &Budget<'_, '_, '_>) -> Result<Slot> {
    budget.work(sites.len())?;
    sites
        .iter()
        .copied()
        .find(|row| row.site.key() == site.key())
        .ok_or_else(invalid)
}

fn fa2(
    plan: &NativePlanV1<'_>,
    rows: &[Row<'_>],
    sites: &[Slot],
    budget: &Budget<'_, '_, '_>,
    output: &mut Tokens<'_>,
) -> Result<()> {
    let mut values = budget.buffer::<[u64; 13]>(plan.operations.len())?;
    let mut carrier = 0;
    for row in rows {
        budget.work(1)?;
        if row.kind == "Available" {
            let mut fields = Cursor::new(row.fields, budget);
            let site = fields.site()?;
            let activation = u64::from(fields.u32()?);
            let generation = u64::from(fields.u32()?);
            let mask = u64::from(fields.u32()?);
            let len = fields.list()?;
            let value = fields.atom()?;
            let payload = match value {
                "Raw" => {
                    require(len == 2 && mask == 0)?;
                    let bits = i64::try_from(fields.int()?).map_err(|_| invalid())? as u64;
                    Some((2, 0xffff_fffd, bits, 0))
                }
                "WideSigned" => {
                    require(len == 3 && mask == 0)?;
                    let nominal = range(plan, fields.atom()?, budget)?;
                    let value = fields.int()?;
                    Some((4, nominal, value as u64, (value >> 64) as u64))
                }
                _ => None,
            };
            if let Some((kind, nominal, low, high)) = payload {
                require(site.operation == row.operation as usize)?;
                let slot = find_slot(sites, site, budget)?;
                require(slot.kind == kind && slot.nominal == nominal)?;
                fields.end()?;
                values.push([
                    carrier,
                    u64::from(row.operation),
                    u64::from(row.work),
                    site.operation as u64,
                    site.index as u64,
                    slot.color,
                    activation,
                    generation,
                    kind,
                    nominal,
                    low,
                    high,
                    mask,
                ])?;
            }
        }
        if !noncarrier(row.kind) {
            carrier += 1;
        }
    }
    list(output, values.len())?;
    for value in values.as_slice() {
        integers(output, value)?;
    }
    Ok(())
}

fn relationships(
    plan: &NativePlanV1<'_>,
    budget: &Budget<'_, '_, '_>,
) -> Result<[Option<ReachRelationship>; MAX_OPERATIONS]> {
    let mut relationships = [None; MAX_OPERATIONS];
    for &relation in &plan.relationships {
        budget.work(1)?;
        let slot = relationships
            .get_mut(relation.operation as usize)
            .ok_or_else(invalid)?;
        require(slot.is_none() && relation.selected_target.is_none())?;
        *slot = Some(relation);
    }
    require(relationships.iter().flatten().count() == plan.operations.len())?;
    Ok(relationships)
}

fn work_operation(works: &[Option<u32>], work: u32) -> Result<u32> {
    if work == 0 {
        Ok(NO_OPERATION)
    } else {
        works
            .get(work as usize)
            .copied()
            .flatten()
            .ok_or_else(invalid)
    }
}

fn pair(lower: u32, upper: u32) -> u64 {
    u64::from(lower) | (u64::from(upper) << 32)
}

fn fa3(
    plan: &NativePlanV1<'_>,
    rows: &[Row<'_>],
    sites: &[Slot],
    relations: &[Option<ReachRelationship>],
    budget: &Budget<'_, '_, '_>,
    output: &mut Tokens<'_>,
) -> Result<()> {
    let mut works = [None; MAX_OPERATIONS + 1];
    let mut work_parents = [0; MAX_OPERATIONS + 1];
    let mut highest = 0_u32;
    let mut carrier = 0;
    let mut values = budget.buffer::<[u64; 7]>(rows.len())?;
    for row in rows {
        budget.work(1)?;
        let op = row.operation as usize;
        let operation = plan.operations.get(op).ok_or_else(invalid)?;
        let parent_operation = work_operation(&works, row.parent)?;
        let words = match row.kind {
            "Reached" => {
                let relation = relations.get(op).copied().flatten().ok_or_else(invalid)?;
                require(
                    row.work == highest.checked_add(1).ok_or_else(invalid)?
                        && row.work as usize <= MAX_OPERATIONS
                        && relation.parent_operation == parent_operation,
                )?;
                highest = row.work;
                works[highest as usize] = Some(row.operation);
                work_parents[highest as usize] = row.parent;
                Some((
                    2,
                    u64::from(row.parent)
                        | (u64::from(relation.operand_ordinal) << 32)
                        | (u64::from(relation.parent_operand_arity) << 48),
                    pair(relation.continuation_operation, relation.producer_operation),
                ))
            }
            "Suspend" => {
                let mut fields = Cursor::new(row.fields, budget);
                let new_work = fields.u32()?;
                let next_operation = fields.u32()?;
                require(new_work == highest.checked_add(1).ok_or_else(invalid)?)?;
                let reason = match fields.atom()? {
                    "Call" => 2,
                    "ShortLeft" | "ShortWrongRhs" => return Err(invalid()),
                    "Argument" | "ConstructorField" | "BinaryLeft" | "BinaryRight"
                    | "Initializer" | "AssignmentRhs" | "ReturnOperand" => 1,
                    _ => return Err(invalid()),
                };
                fields.end()?;
                Some((
                    3,
                    pair(new_work, next_operation),
                    pair(row.operation, reason),
                ))
            }
            "Complete" => {
                require(work_operation(&works, row.work)? == row.operation)?;
                let (next_work, next_op) = if operation.role == PlanRole::Statement {
                    let mut matches = relations.iter().flatten().filter(|relation| {
                        relation.producer_operation == row.operation
                            && relation.parent_operation == parent_operation
                            && relation.operand_ordinal == u16::MAX
                    });
                    budget.work(relations.len())?;
                    let next = matches.next().ok_or_else(invalid)?.operation;
                    require(matches.next().is_none())?;
                    (highest.checked_add(1).ok_or_else(invalid)?, next)
                } else {
                    (row.parent, parent_operation)
                };
                let (disposition, color) = match operation.role {
                    PlanRole::Statement => (3, NO_OPERATION),
                    PlanRole::Entry if row.parent == 0 => (4, NO_OPERATION),
                    PlanRole::Entry | PlanRole::Terminator | PlanRole::Expression => {
                        let source = match operation.role {
                            PlanRole::Entry => parent_operation as usize,
                            PlanRole::Terminator if operation.function == plan.root => op,
                            PlanRole::Terminator => {
                                let caller =
                                    *work_parents.get(row.parent as usize).ok_or_else(invalid)?;
                                work_operation(&works, caller)? as usize
                            }
                            _ => op,
                        };
                        let slot = find_slot(
                            sites,
                            Site {
                                operation: source,
                                index: 0,
                            },
                            budget,
                        )?;
                        (1, u32::try_from(slot.color).map_err(|_| invalid())?)
                    }
                };
                Some((4, pair(disposition, color), pair(next_work, next_op)))
            }
            _ => None,
        };
        if let Some((tag, first, second)) = words {
            values.push([
                carrier,
                tag,
                u64::from(row.work),
                u64::from(row.operation),
                u64::from(row.work),
                first,
                second,
            ])?;
        }
        if !noncarrier(row.kind) {
            carrier += 1;
        }
    }
    require(highest as usize == plan.operations.len())?;
    list(output, values.len())?;
    for value in values.as_slice() {
        integers(output, value)?;
    }
    Ok(())
}

fn leave(row: Row<'_>, sites: &[Slot], budget: &Budget<'_, '_, '_>) -> Result<[u64; 4]> {
    require(row.kind == "Leave")?;
    let mut fields = Cursor::new(row.fields, budget);
    let leaving = fields.u32()?;
    let parent = fields.u32()?;
    let action = match fields.atom()? {
        "Return" => 1,
        "Trap" => 2,
        "Limit" => 3,
        _ => return Err(invalid()),
    };
    let ancestor = fields.optional_operation()?;
    let slot = if action == 1 {
        u32::try_from(find_slot(sites, fields.site()?, budget)?.color).map_err(|_| invalid())?
    } else {
        NO_OPERATION
    };
    fields.end()?;
    Ok([
        u64::from(parent),
        u64::from(leaving),
        pair(row.operation, ancestor),
        pair(slot, action),
    ])
}

fn leaves(
    rows: &[Row<'_>],
    sites: &[Slot],
    budget: &Budget<'_, '_, '_>,
    out: &mut Tokens<'_>,
) -> Result<()> {
    budget.work(rows.len())?;
    list(out, rows.iter().filter(|row| row.kind == "Leave").count())?;
    let mut carrier = 0;
    for row in rows {
        budget.work(1)?;
        if row.kind == "Leave" {
            let [parent, leaving, payload0, payload1] = leave(*row, sites, budget)?;
            integers(out, &[carrier, parent, leaving, payload0, payload1])?;
        }
        if !noncarrier(row.kind) {
            carrier += 1;
        }
    }
    Ok(())
}

fn failed_frontier(
    input: &[Token],
    cuts: &[Cut],
    sites: &[Slot],
    budget: &Budget<'_, '_, '_>,
    out: &mut Tokens<'_>,
) -> Result<()> {
    let mut cursor = Cursor::new(input, budget);
    require(cursor.list()? == cuts.len())?;
    budget.work(cuts.len())?;
    list(
        out,
        cuts.iter()
            .filter(|cut| cut.prospective > cut.previous_maximum)
            .count(),
    )?;
    for cut in cuts {
        let mut stop = Cursor::new(cursor.subtree()?, budget);
        require(stop.list()? == 9)?;
        require(stop.usize()? == cut.ordinal && stop.usize()? == cut.row)?;
        let witness = stop.u32()?;
        let reachable = stop.boolean()?;
        require(witness.checked_add(1) == Some(cut.prospective))?;
        require(reachable == (cut.prospective > cut.previous_maximum))?;
        let blocker = stop.int()?;
        let works = stop.subtree()?;
        stop.subtree()?; // Held rows are checked by the source-path custody walk.
        stop.subtree()?; // The frontier compact proof refers to that checked state.
        let suffix = stop.subtree()?;
        stop.end()?;
        if !reachable {
            continue;
        }
        require(blocker == -1)?;
        list(out, 8)?;
        for value in [
            cut.ordinal as u64,
            cut.preceding_carrier,
            u64::from(cut.previous_maximum),
            u64::from(witness),
            u64::from(cut.preceding_fuel),
            u64::from(cut.high_water),
        ] {
            uint(out, value)?;
        }

        let mut open = Cursor::new(works, budget);
        let n = open.list()?;
        let excluded = usize::from(cut.meter == 0);
        require(n >= excluded && n <= MAX_OPERATIONS)?;
        list(out, n - excluded)?;
        for index in 0..n {
            require(open.list()? == 4)?;
            let work = open.u32()?;
            for _ in 0..3 {
                open.u32()?;
            }
            if index >= excluded {
                uint(out, u64::from(work))?;
            }
        }
        open.end()?;

        let mut effects = Cursor::new(suffix, budget);
        let count = effects.list()?;
        let mut available = effects.remaining;
        require((2..=6).contains(&count))?;
        let mut n = 0;
        for index in 0..count {
            let effect = row(effects.subtree()?, budget)?;
            match (index, effect.kind) {
                (0, "LimitStop") => {
                    let mut fields = Cursor::new(effect.fields, budget);
                    require(fields.usize()? == cut.meter + 1)?;
                    fields.atom()?;
                    require(fields.usize()? == cut.ordinal)?;
                    fields.u32()?;
                    require(fields.u32()? == cut.prospective)?;
                    fields.end()?;
                }
                (_, "Leave") if index > 0 && index + 1 < count => n += 1,
                (_, "AbandonHold") if index > 0 && index + 1 < count => {}
                (_, "Terminal") if index + 1 == count => {
                    let mut fields = Cursor::new(effect.fields, budget);
                    require(fields.atom()? == "Limit")?;
                    require(fields.u32()? == cut.preceding_fuel)?;
                    require(fields.u32()? == cut.high_water)?;
                    fields.u32()?;
                    fields.u32()?;
                    fields.end()?;
                }
                _ => return Err(invalid()),
            }
        }
        effects.end()?;
        list(out, n)?;
        for _ in 0..count {
            let mut cursor = Cursor::new(available, budget);
            let effect = row(cursor.subtree()?, budget)?;
            if effect.kind == "Leave" {
                integers(out, &leave(effect, sites, budget)?)?;
            }
            available = cursor.remaining;
        }
        require(available.is_empty())?;
    }
    cursor.end()
}

fn retained_root_record(rows: &[Row<'_>], budget: &Budget<'_, '_, '_>) -> Result<[i128; 2]> {
    budget.work(rows.len())?;
    let mut mutations = rows.iter().filter(|row| row.kind == "Mutation");
    let mutation = mutations.next().ok_or_else(invalid)?;
    require(mutations.next().is_none())?;
    let mut fields = Cursor::new(mutation.fields, budget);
    fields.site()?;
    for _ in 0..4 {
        fields.u32()?;
    }
    fields.site()?;
    fields.u32()?;
    require(fields.list()? == 2 && fields.atom()? == "State" && fields.list()? == 2)?;
    let result = [fields.int()?, fields.int()?];
    fields.end()?;
    Ok(result)
}

fn cases(
    cuts: &[Cut],
    maximum: [u32; 4],
    retained: [i128; 2],
    budget: &Budget<'_, '_, '_>,
    out: &mut Tokens<'_>,
) -> Result<()> {
    let meters = ["Fuel", "CallDepth", "ExpressionDepth", "Storage"];
    let zero = [
        "zero-Fuel",
        "zero-CallDepth",
        "zero-ExpressionDepth",
        "zero-Storage",
    ];
    list(out, 13)?;
    for case in 0..13 {
        budget.work(1)?;
        let mut limits = maximum;
        let (name, boundary, count, keep) = match case {
            0..=3 => {
                limits[case] = 0;
                (zero[case], "PreEntryInvalidLimit", EVENT_CAPACITY, false)
            }
            4..=11 => {
                let meter = [1, 2, 0, 3][(case - 4) / 2];
                limits[meter] -= 1 - (case - 4) as u32 % 2;
                (
                    meters[meter],
                    "Semantic",
                    EVENT_CAPACITY,
                    meter == 0 || meter == 3,
                )
            }
            _ => ("event-exhaustion", "EvidenceExhausted", 1, false),
        };
        list(out, 9)?;
        uint(out, case as u64)?;
        out.push(Token::Atom(name))?;
        integers(out, &limits.map(u64::from))?;
        uint(out, SLOT_CAPACITY as u64)?;
        uint(out, count as u64)?;
        out.push(Token::Atom(boundary))?;
        uint(out, 0)?;
        let first_denial = if (4..=11).contains(&case) {
            budget.work(cuts.len())?;
            cuts.iter().find(|cut| cut.prospective > limits[cut.meter])
        } else {
            None
        };
        match first_denial {
            Some(cut) => uint(out, cut.ordinal as u64)?,
            None => out.push(Token::Null)?,
        }
        if keep {
            list(out, 2)?;
            out.push(Token::Int(retained[0]))?;
            out.push(Token::Int(retained[1]))?;
        } else {
            out.push(Token::Null)?;
        }
    }
    Ok(())
}

fn operation_facts(
    plan: &NativePlanV1<'_>,
    rows: &[Row<'_>],
    sites: &[Slot],
    relations: &[Option<ReachRelationship>],
    budget: &Budget<'_, '_, '_>,
    out: &mut Tokens<'_>,
) -> Result<()> {
    list(out, plan.operations.len())?;
    for (index, operation) in plan.operations.iter().enumerate() {
        budget.work(1)?;
        list(out, 7)?;
        uint(out, index as u64)?;
        uint(out, 1)?;
        let mut depth = 0;
        let relation = relations
            .get(index)
            .copied()
            .flatten()
            .ok_or_else(invalid)?;
        if operation.role == PlanRole::Expression {
            let mut current = index;
            loop {
                budget.work(1)?;
                depth += 1;
                require(depth <= 4)?;
                let parent = relations
                    .get(current)
                    .copied()
                    .flatten()
                    .ok_or_else(invalid)?;
                current = parent.parent_operation as usize;
                let parent = plan.operations.get(current).ok_or_else(invalid)?;
                if parent.role != PlanRole::Expression {
                    break;
                }
            }
        }
        uint(out, depth)?;
        if relation.continuation_operation == NO_OPERATION {
            out.push(Token::Null)?;
        } else {
            uint(out, u64::from(relation.continuation_operation))?;
        }
        uint(out, 1)?; // Generated operation responsibility.
        budget.work(sites.len() * 2)?;
        let owned = sites.iter().filter(|site| site.site.operation == index);
        list(out, owned.clone().count())?;
        for slot in owned {
            list(out, 7)?;
            slot.site.emit(out)?;
            for value in [
                slot.owner,
                slot.role,
                slot.subject,
                slot.kind,
                slot.nominal,
                slot.color,
            ] {
                uint(out, value)?;
            }
        }
        budget.work(rows.len() * 2)?;
        let indices = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.operation as usize == index);
        let count = indices.clone().count();
        if count == 0 {
            list(out, 0)?;
        } else {
            list(out, 1)?;
            list(out, 2)?;
            uint(out, 0)?;
            list(out, count)?;
            for (index, _) in indices {
                uint(out, index as u64)?;
            }
        }
    }
    Ok(())
}

/// Append the three contiguous supplemental domains in canonical map order.
pub(super) fn append_supplement(
    plan: &NativePlanV1<'_>,
    budget: &Budget<'_, '_, '_>,
    live_rows: &[Token],
    stops: &[Token],
    live_sites: &[Token],
    output: &mut Tokens<'_>,
) -> Result<()> {
    require(plan.root == FunctionId(3) && plan.operations.len() <= MAX_OPERATIONS)?;
    let sites = site_table(plan, budget, live_sites)?;
    let rows = rows(live_rows, budget)?;
    let (cuts, maximum) = cuts(rows.as_slice(), budget)?;
    let relations = relationships(plan, budget)?;

    output.extend_from_slice(&[
        Token::Key("lifecycle_bindings"),
        Token::Map(1),
        Token::Key("nominal"),
        Token::Map(4),
        Token::Key("fa2"),
    ])?;
    fa2(plan, rows.as_slice(), sites.as_slice(), budget, output)?;
    output.push(Token::Key("fa3"))?;
    fa3(
        plan,
        rows.as_slice(),
        sites.as_slice(),
        &relations,
        budget,
        output,
    )?;
    output.push(Token::Key("failed_frontier"))?;
    failed_frontier(stops, cuts.as_slice(), sites.as_slice(), budget, output)?;
    output.push(Token::Key("leaves"))?;
    leaves(rows.as_slice(), sites.as_slice(), budget, output)?;

    output.push(Token::Key("named_cases"))?;
    let retained = retained_root_record(rows.as_slice(), budget)?;
    cases(cuts.as_slice(), maximum, retained, budget, output)?;
    output.push(Token::Key("operation_facts"))?;
    operation_facts(
        plan,
        rows.as_slice(),
        sites.as_slice(),
        &relations,
        budget,
        output,
    )
}
