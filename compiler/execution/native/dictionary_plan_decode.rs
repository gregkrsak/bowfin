//! Bounded structural decoding of the selected compute wire profile.
//! Only an independently checked original approval can give these bytes authority.

use super::{
    carrier::{SCHEDULE, SCHEDULE_ID},
    compute_join_budget::{Budget, Buffer},
};
use crate::execution::{ErrorKind, ExecutionError};

const CEILING: usize = 65_536;
const HEADER_BYTES: usize = 21;
const FRAME_COUNT: usize = 13;
const FRAME_HEADER: usize = 5;
const OPERATIONS: u32 = 40;
const QUALIFIED: u32 = 8;
const OCCURRENCES: u32 = 64;
const MAX_ROWS: usize = 16_384;
const COMMON_CUTS: usize = 111;
const QUALIFIED_CUTS: usize = 3;
const MAX_EXPRESSION_NODES: usize = 23;
const MAX_BLOCKS: usize = 9;
const MAX_STATEMENTS: usize = 5;
const MAX_FUNCTIONS: usize = 3;
const SLOT_COUNT: u16 = 16;

type Result<T> = std::result::Result<T, ExecutionError>;
type Charge<'a> = &'a dyn Fn(usize) -> Result<()>;

fn invalid(label: &'static str) -> ExecutionError {
    ExecutionError::integrity(label)
}

fn need(condition: bool, label: &'static str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(invalid(label))
    }
}

#[derive(Clone, Copy)]
pub(super) struct GeometryRow<'a> {
    pub(super) operation: u32,
    pub(super) occurrence: u32,
    pub(super) cut_ordinal: u16,
    pub(super) key_bytes: &'a [u8],
    pub(super) body: &'a [u8],
}

pub(super) struct Decoded<'bytes, 'budget> {
    sections: [&'bytes [u8]; FRAME_COUNT],
    geometry: Buffer<'budget, GeometryRow<'bytes>>,
}

impl<'bytes> Decoded<'bytes, '_> {
    pub(super) fn section(&self, tag: u8) -> Option<&'bytes [u8]> {
        self.sections.get(usize::from(tag.checked_sub(1)?)).copied()
    }

    pub(super) fn geometry(&self) -> &[GeometryRow<'bytes>] {
        self.geometry.as_slice()
    }
}

struct Reader<'a, 'meter> {
    bytes: &'a [u8],
    at: usize,
    charge: Charge<'meter>,
}

impl<'a, 'meter> Reader<'a, 'meter> {
    fn new(bytes: &'a [u8], charge: Charge<'meter>) -> Self {
        Self {
            bytes,
            at: 0,
            charge,
        }
    }

    fn remaining(&self) -> usize {
        self.bytes.len() - self.at
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        // A hostile length does not debit work proportional to bytes absent
        // from its enclosing region.
        if count > self.remaining() {
            (self.charge)(1)?;
            return Err(invalid("N1 dictionary plan region"));
        }
        (self.charge)(count + 1)?;
        let start = self.at;
        self.at += count;
        Ok(&self.bytes[start..self.at])
    }

    fn sub(&mut self, count: usize) -> Result<Self> {
        Ok(Self::new(self.take(count)?, self.charge))
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?
            .try_into()
            .map_err(|_| invalid("N1 dictionary plan fixed width"))
    }

    fn byte(&mut self) -> Result<u8> {
        Ok(self.fixed::<1>()?[0])
    }

    fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.fixed()?))
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.fixed()?))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.fixed()?))
    }

    fn tag(&mut self, minimum: u8, maximum: u8) -> Result<u8> {
        let tag = self.byte()?;
        need((minimum..=maximum).contains(&tag), "N1 dictionary plan tag")?;
        Ok(tag)
    }

    fn option<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<Option<T>> {
        if self.tag(0, 1)? == 1 {
            Ok(Some(read(self)?))
        } else {
            Ok(None)
        }
    }

    fn count(&mut self, maximum: usize) -> Result<usize> {
        let count =
            usize::try_from(self.u32()?).map_err(|_| invalid("N1 dictionary plan count"))?;
        need(count <= maximum, "N1 dictionary plan count")?;
        Ok(count)
    }

    fn uleb(&mut self) -> Result<u64> {
        let mut value = 0;
        for group in 0..10 {
            let byte = self.byte()?;
            if group == 9 && byte > 1 {
                return Err(invalid("N1 dictionary plan ULEB overflow"));
            }
            value |= u64::from(byte & 0x7f) << (group * 7);
            if byte < 0x80 {
                need(
                    group == 0 || byte != 0,
                    "N1 dictionary plan nonminimal ULEB",
                )?;
                return Ok(value);
            }
        }
        Err(invalid("N1 dictionary plan ULEB overflow"))
    }

    fn closed(&self) -> Result<()> {
        need(self.remaining() == 0, "N1 dictionary plan trailing bytes")
    }
}

fn frames<'bytes>(
    bytes: &'bytes [u8],
    cap: usize,
    charge: Charge<'_>,
) -> Result<[&'bytes [u8]; FRAME_COUNT]> {
    charge(1)?;
    need(cap <= CEILING, "N1 dictionary plan configured ceiling")?;
    if bytes.len() > cap {
        return Err(ExecutionError::new(
            ErrorKind::ConfiguredLimit("N1 dictionary plan bytes"),
            crate::execution::START,
        ));
    }
    let mut reader = Reader::new(bytes, charge);
    need(
        bytes.len() >= HEADER_BYTES && reader.take(8)? == b"BWN1DCT1",
        "N1 dictionary plan magic",
    )?;
    need(
        reader.u32()? == 2 && reader.u32()? == 2,
        "N1 dictionary plan version or root",
    )?;
    need(
        usize::try_from(reader.u32()?).ok() == Some(bytes.len())
            && usize::from(reader.byte()?) == FRAME_COUNT,
        "N1 dictionary plan object extent",
    )?;
    let mut sections = [bytes; FRAME_COUNT];
    for (index, section) in sections.iter_mut().enumerate() {
        need(
            usize::from(reader.byte()?) == index + 1,
            "N1 dictionary plan frame order",
        )?;
        let length = reader.count(CEILING)?;
        let required_headers = (FRAME_COUNT - index - 1) * FRAME_HEADER;
        need(
            length != 0 && reader.remaining().saturating_sub(required_headers) >= length,
            "N1 dictionary plan frame extent",
        )?;
        *section = reader.take(length)?;
    }
    reader.closed()?;
    Ok(sections)
}

fn association(reader: &mut Reader<'_, '_>) -> Result<()> {
    // These digests are structurally fixed-width. They remain unverified
    // until the semantic validator checks the original retained capability.
    reader.take(64)?;
    need(
        reader.take(3)? == [1, 2, 1] && u64::from(reader.u32()?) == SCHEDULE_ID,
        "N1 dictionary plan profile",
    )?;
    for expected in SCHEDULE {
        need(
            reader.u64()? == expected,
            "N1 dictionary plan logical schedule",
        )?;
    }
    reader.closed()
}

fn span(reader: &mut Reader<'_, '_>) -> Result<()> {
    let line = reader.u32()?;
    let column = reader.u32()?;
    let start = reader.u32()?;
    let end = reader.u32()?;
    need(
        line != 0 && column != 0 && start <= end,
        "N1 dictionary plan source span",
    )
}

fn index(reader: &mut Reader<'_, '_>, limit: usize) -> Result<u32> {
    let value = reader.u32()?;
    need(
        usize::try_from(value).is_ok_and(|value| value < limit),
        "N1 dictionary plan index",
    )?;
    Ok(value)
}

fn operation_index(reader: &mut Reader<'_, '_>) -> Result<u32> {
    index(reader, OPERATIONS as usize)
}

#[derive(Default)]
struct Catalog {
    ranges: usize,
    records: usize,
    fields: usize,
    locals: usize,
    parameters: usize,
}

fn value_type(reader: &mut Reader<'_, '_>, catalog: &Catalog) -> Result<()> {
    match reader.tag(1, 3)? {
        2 => {
            index(reader, catalog.ranges)?;
        }
        3 => {
            index(reader, catalog.records)?;
        }
        _ => (),
    }
    Ok(())
}

fn source_tables(reader: &mut Reader<'_, '_>) -> Result<Catalog> {
    let ranges = reader.count(3)?;
    for expected in 0..ranges {
        need(
            reader.count(3)? == expected,
            "N1 dictionary plan range order",
        )?;
        let low = i64::from_le_bytes(reader.fixed()?);
        let high = i64::from_le_bytes(reader.fixed()?);
        need(low <= high, "N1 dictionary plan range bounds")?;
        span(reader)?;
    }
    let records = reader.count(1)?;
    let mut declared_fields = 0;
    for expected in 0..records {
        need(
            reader.count(1)? == expected,
            "N1 dictionary plan record order",
        )?;
        span(reader)?;
        declared_fields = reader.count(2)?;
        for field in 0..declared_fields {
            need(
                reader.count(2)? == field,
                "N1 dictionary plan record field order",
            )?;
        }
    }
    let fields = reader.count(2)?;
    need(fields == declared_fields, "N1 dictionary plan field count")?;
    let mut catalog = Catalog {
        ranges,
        records,
        fields,
        ..Catalog::default()
    };
    for expected in 0..fields {
        need(
            reader.count(2)? == expected,
            "N1 dictionary plan field order",
        )?;
        index(reader, records)?;
        value_type(reader, &catalog)?;
        span(reader)?;
    }
    catalog.locals = reader.count(3)?;
    for expected in 0..catalog.locals {
        need(
            reader.count(3)? == expected,
            "N1 dictionary plan local order",
        )?;
        reader.u32()?; // A source catalog owner may be outside the selected closure.
        reader.tag(0, 1)?;
        value_type(reader, &catalog)?;
        span(reader)?;
    }
    catalog.parameters = reader.count(1)?;
    for expected in 0..catalog.parameters {
        need(
            reader.count(1)? == expected,
            "N1 dictionary plan parameter order",
        )?;
        reader.u32()?;
        value_type(reader, &catalog)?;
        span(reader)?;
    }
    reader.closed()?;
    Ok(catalog)
}

struct Expressions {
    nodes: usize,
    calls: [u32; MAX_EXPRESSION_NODES],
    call_count: usize,
}

impl Default for Expressions {
    fn default() -> Self {
        Self {
            nodes: 0,
            calls: [0; MAX_EXPRESSION_NODES],
            call_count: 0,
        }
    }
}

impl Expressions {
    fn read(&mut self, reader: &mut Reader<'_, '_>, catalog: &Catalog, depth: usize) -> Result<()> {
        need(
            depth <= 4 && self.nodes < MAX_EXPRESSION_NODES,
            "N1 dictionary plan expression bounds",
        )?;
        self.nodes += 1;
        match reader.tag(1, 4)? {
            3 => {
                index(reader, catalog.ranges)?;
            }
            4 => {
                index(reader, catalog.records)?;
            }
            _ => (),
        }
        span(reader)?;
        match reader.tag(1, 9)? {
            1 => {
                reader.tag(0, 1)?;
            }
            2 | 3 => {
                reader.u64()?;
            }
            4 => {
                index(reader, catalog.parameters)?;
            }
            5 => {
                index(reader, catalog.locals)?;
            }
            6 => {
                let count = if reader.tag(1, 2)? == 1 {
                    catalog.parameters
                } else {
                    catalog.locals
                };
                index(reader, count)?;
                index(reader, catalog.records)?;
                index(reader, catalog.fields)?;
            }
            7 => {
                index(reader, catalog.records)?;
                let mut fields = 0_u8;
                for _ in 0..reader.count(2)? {
                    let field = index(reader, catalog.fields)?;
                    let bit = 1 << field;
                    need(
                        fields & bit == 0,
                        "N1 dictionary plan duplicate initializer",
                    )?;
                    fields |= bit;
                    span(reader)?;
                    self.read(reader, catalog, depth + 1)?;
                }
            }
            8 => {
                self.calls[self.call_count] = reader.u32()?;
                self.call_count += 1;
                for _ in 0..reader.count(1)? {
                    self.read(reader, catalog, depth + 1)?;
                }
            }
            9 => {
                reader.tag(1, 4)?;
                self.read(reader, catalog, depth + 1)?;
                self.read(reader, catalog, depth + 1)?;
            }
            _ => return Err(invalid("N1 dictionary plan expression tag")),
        }
        Ok(())
    }

    fn validate_calls(&self, functions: &Functions, charge: Charge<'_>) -> Result<()> {
        for &id in &self.calls[..self.call_count] {
            charge(MAX_FUNCTIONS)?;
            functions.get(id)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
struct Function {
    id: u32,
    blocks: usize,
    statements: [usize; MAX_BLOCKS],
}

#[derive(Default)]
struct Functions {
    rows: [Function; MAX_FUNCTIONS],
    count: usize,
}

impl Functions {
    fn get(&self, id: u32) -> Result<&Function> {
        self.rows[..self.count]
            .iter()
            .find(|function| function.id == id)
            .ok_or_else(|| invalid("N1 dictionary plan function identity"))
    }
}

fn functions(reader: &mut Reader<'_, '_>, catalog: &Catalog) -> Result<Functions> {
    let count = reader.count(MAX_FUNCTIONS)?;
    need(count != 0, "N1 dictionary plan function count")?;
    let mut functions = Functions::default();
    let mut expressions = Expressions::default();
    let mut all_blocks = 0;
    let mut all_statements = 0;
    for _ in 0..count {
        let id = reader.u32()?;
        need(
            functions.get(id).is_err(),
            "N1 dictionary plan duplicate function",
        )?;
        let entry = reader.u32()?;
        let blocks = reader.count(MAX_BLOCKS - all_blocks)?;
        need(
            usize::try_from(entry).is_ok_and(|entry| entry < blocks),
            "N1 dictionary plan function entry",
        )?;
        all_blocks += blocks;
        let mut function = Function {
            id,
            blocks,
            ..Function::default()
        };
        for block in 0..blocks {
            need(
                reader.count(MAX_BLOCKS)? == block,
                "N1 dictionary plan block order",
            )?;
            reader.tag(1, 3)?;
            span(reader)?;
            let statements = reader.count(MAX_STATEMENTS - all_statements)?;
            function.statements[block] = statements;
            all_statements += statements;
            for _ in 0..statements {
                let statement = reader.tag(1, 2)?;
                index(reader, catalog.locals)?;
                if statement == 2 {
                    index(reader, catalog.records)?;
                    index(reader, catalog.fields)?;
                    span(reader)?;
                    span(reader)?;
                }
                span(reader)?;
                expressions.read(reader, catalog, 1)?;
            }
            let terminator = reader.tag(1, 3)?;
            if terminator <= 2 {
                index(reader, blocks)?;
            }
            if terminator == 2 {
                index(reader, blocks)?;
            }
            if terminator >= 2 {
                expressions.read(reader, catalog, 1)?;
            }
        }
        functions.rows[functions.count] = function;
        functions.count += 1;
    }
    functions.get(2)?;
    expressions.validate_calls(&functions, reader.charge)?;
    reader.closed()?;
    Ok(functions)
}

fn edges(reader: &mut Reader<'_, '_>, functions: &Functions) -> Result<()> {
    for expected in 0..reader.count(18)? {
        need(
            reader.count(18)? == expected,
            "N1 dictionary plan edge identity",
        )?;
        (reader.charge)(MAX_FUNCTIONS)?;
        let function = functions.get(reader.u32()?)?;
        index(reader, function.blocks)?;
        index(reader, function.blocks)?;
        reader.tag(1, 3)?;
    }
    reader.closed()
}

fn operation_identity(
    reader: &mut Reader<'_, '_>,
    catalog: &Catalog,
    functions: &Functions,
) -> Result<()> {
    (reader.charge)(MAX_FUNCTIONS)?;
    let function = functions.get(reader.u32()?)?;
    let block = index(reader, function.blocks)? as usize;
    reader.option(|reader| index(reader, function.statements[block] + 1))?;
    let role = reader.tag(1, 4)?;
    reader.option(|reader| index(reader, OPERATIONS as usize))?;
    span(reader)?;
    reader.tag(1, 4)?;
    let has_expression = reader.tag(0, 1)? == 1;
    need(
        has_expression == (role == 4),
        "N1 dictionary plan operation role",
    )?;
    if has_expression {
        let mut expressions = Expressions::default();
        expressions.read(reader, catalog, 1)?;
        expressions.validate_calls(functions, reader.charge)?;
    }
    let mut children = 0_u64;
    for _ in 0..reader.count(OPERATIONS as usize)? {
        let bit = 1 << operation_index(reader)?;
        need(children & bit == 0, "N1 dictionary plan duplicate child")?;
        children |= bit;
    }
    Ok(())
}

fn relationship(reader: &mut Reader<'_, '_>) -> Result<()> {
    operation_index(reader)?;
    let parent = reader.u32()?;
    let ordinal = reader.u16()?;
    let arity = reader.u16()?;
    let continuation = reader.u32()?;
    let producer = reader.u32()?;
    let is_operation = |id| id < OPERATIONS || id == u32::MAX;
    need(
        is_operation(parent) && is_operation(continuation) && is_operation(producer),
        "N1 dictionary plan relationship operation",
    )?;
    need(
        (ordinal == u16::MAX && arity == 0)
            || (ordinal < arity && usize::from(arity) <= OPERATIONS as usize),
        "N1 dictionary plan relationship arity",
    )?;
    reader.option(|reader| index(reader, MAX_BLOCKS))?;
    Ok(())
}

fn relationships(reader: &mut Reader<'_, '_>) -> Result<()> {
    let mut prior = BufferlessRelationships::default();
    for _ in 0..reader.count(128)? {
        let start = reader.at;
        relationship(reader)?;
        let row = &reader.bytes[start..reader.at];
        prior.check(row, reader.charge)?;
    }
    reader.closed()
}

// Canonical relationship order is source-owned. P1 rejects a duplicate
// relationship without treating raw byte order as original source order.
struct BufferlessRelationships<'a> {
    rows: [&'a [u8]; 128],
    len: usize,
}

impl Default for BufferlessRelationships<'_> {
    fn default() -> Self {
        Self {
            rows: [&[]; 128],
            len: 0,
        }
    }
}

impl<'a> BufferlessRelationships<'a> {
    fn check(&mut self, row: &'a [u8], charge: Charge<'_>) -> Result<()> {
        for prior in &self.rows[..self.len] {
            charge(prior.len().min(row.len()) + 1)?;
            need(*prior != row, "N1 dictionary plan duplicate relationship")?;
        }
        self.rows[self.len] = row;
        self.len += 1;
        Ok(())
    }
}

fn slot(reader: &mut Reader<'_, '_>) -> Result<u16> {
    let value = reader.u16()?;
    need(value < SLOT_COUNT, "N1 dictionary plan slot index")?;
    Ok(value)
}

fn slot_site(reader: &mut Reader<'_, '_>, functions: &Functions) -> Result<()> {
    operation_index(reader)?;
    reader.tag(1, 9)?;
    reader.u32()?;
    (reader.charge)(MAX_FUNCTIONS)?;
    functions.get(reader.u32()?)?;
    reader.tag(1, 4)?;
    reader.u32()?;
    reader.tag(1, 3)?;
    reader.tag(1, 2)?;
    slot(reader)?;
    for _ in 0..reader.count(64)? {
        reader.tag(1, 4)?;
        operation_index(reader)?;
        reader.tag(1, 3)?;
    }
    Ok(())
}

fn operand(reader: &mut Reader<'_, '_>, depth: usize) -> Result<()> {
    need(depth <= 4, "N1 dictionary plan operand depth")?;
    match reader.tag(1, 31)? {
        1 => {
            reader.u64()?;
        }
        16 => {
            slot(reader)?;
            reader.tag(0, 1)?;
        }
        17 | 29 => {
            slot(reader)?;
        }
        tag @ 18..=20 => {
            let children = if tag == 20 { 3 } else { 2 };
            for _ in 0..children {
                operand(reader, depth + 1)?;
            }
        }
        _ => (),
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Step {
    kind: u8,
    condition: u8,
    meter: u8,
}

fn template_step(reader: &mut Reader<'_, '_>, steps: usize) -> Result<Step> {
    let kind = reader.tag(1, 14)?;
    let condition = reader.tag(1, 9)?;
    let meter = reader.tag(0, 4)?;
    let child = reader.option(operation_index)?;
    let suspension = reader.tag(0, 3)?;
    let completion = reader
        .option(|reader| {
            reader.tag(1, 4)?;
            reader.option(slot)?;
            match reader.tag(1, 3)? {
                1 => {
                    operation_index(reader)?;
                }
                2 => relationship(reader)?,
                _ => (),
            }
            Ok(())
        })?
        .is_some();
    need(
        (kind == 3) == (suspension != 0)
            && (kind == 3) == child.is_some()
            && (kind == 4) == completion
            && (matches!(kind, 1 | 13) == (meter != 0)),
        "N1 dictionary plan template shape",
    )?;
    reader.option(slot)?;
    reader.option(slot)?;
    reader.tag(0, 2)?;
    reader.tag(0, 5)?;
    reader.u16()?;
    reader.u16()?;
    for _ in 0..4 {
        operand(reader, 0)?;
    }
    reader.option(|reader| {
        let component = reader.u16()?;
        need(component < 2, "N1 dictionary plan growth component")
    })?;
    for _ in 0..2 {
        if reader.tag(1, 4)? == 1 {
            // This plan grammar permits a local jump to the terminating
            // boundary after its final template step.
            index(reader, steps + 1)?;
        }
    }
    reader.u32()?;
    Ok(Step {
        kind,
        condition,
        meter,
    })
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Cut {
    operation: u32,
    index: u32,
    meter: u8,
}

struct Cuts {
    common: [Cut; COMMON_CUTS],
    qualified: [[Cut; QUALIFIED_CUTS]; 2],
}

fn facts(
    reader: &mut Reader<'_, '_>,
    functions: &Functions,
    operation: u32,
    expected_steps: Option<usize>,
    cuts: &mut [Cut],
) -> Result<usize> {
    reader.tag(0, 1)?; // Fuel charge is encoded separately from its cut.
    reader.tag(0, 4)?;
    reader.option(operation_index)?;
    for _ in 0..reader.count(MAX_ROWS)? {
        slot_site(reader, functions)?;
    }
    let steps = reader.count(MAX_ROWS)?;
    need(
        steps != 0 && expected_steps.map_or(true, |expected| expected == steps),
        "N1 dictionary plan template length",
    )?;
    let mut cut_count = 0;
    for index in 0..steps {
        let step = template_step(reader, steps)?;
        if step.kind == 1 {
            let entry = cuts
                .get_mut(cut_count)
                .ok_or_else(|| invalid("N1 dictionary plan template cuts"))?;
            *entry = Cut {
                operation,
                index: index as u32,
                meter: step.meter,
            };
            cut_count += 1;
        }
    }
    if reader.tag(1, 2)? == 2 {
        let width = reader.count(64)?;
        need(
            width != 0 && reader.take(width)?.is_ascii(),
            "N1 dictionary plan primitive name",
        )?;
    }
    Ok(cut_count)
}

fn operations(
    reader: &mut Reader<'_, '_>,
    catalog: &Catalog,
    functions: &Functions,
) -> Result<Cuts> {
    need(
        reader.u32()? == OPERATIONS,
        "N1 dictionary plan operation count",
    )?;
    let mut cuts = Cuts {
        common: [Cut::default(); COMMON_CUTS],
        qualified: [[Cut::default(); QUALIFIED_CUTS]; 2],
    };
    let mut common_count = 0;
    for operation in 0..OPERATIONS {
        let qualified = operation == QUALIFIED;
        need(
            reader.byte()? == if qualified { 2 } else { 1 },
            "N1 dictionary plan operation envelope kind",
        )?;
        let length = usize::from(reader.u16()?);
        let mut envelope = reader.sub(length)?;
        operation_identity(&mut envelope, catalog, functions)?;
        if qualified {
            for (index, target) in cuts.qualified.iter_mut().enumerate() {
                let length = usize::from(envelope.u16()?);
                let mut variant = envelope.sub(length)?;
                need(
                    facts(&mut variant, functions, operation, Some(9 + index), target)?
                        == QUALIFIED_CUTS,
                    "N1 dictionary plan qualified cuts",
                )?;
                variant.closed()?;
            }
        } else {
            common_count += facts(
                &mut envelope,
                functions,
                operation,
                None,
                &mut cuts.common[common_count..],
            )?;
        }
        envelope.closed()?;
    }
    need(
        common_count == COMMON_CUTS,
        "N1 dictionary plan common cuts",
    )?;
    reader.closed()?;
    Ok(cuts)
}

fn links(
    reader: &mut Reader<'_, '_>,
    catalog: &Catalog,
    functions: &Functions,
    cuts: &Cuts,
) -> Result<()> {
    need(
        reader.u32()? == QUALIFIED && reader.u32()? == 1,
        "N1 dictionary plan qualified operation or parent",
    )?;
    index(reader, catalog.locals)?;
    let caller = reader.u32()?;
    let callee = reader.u32()?;
    need(
        caller == 2 && caller != callee,
        "N1 dictionary plan qualified function",
    )?;
    functions.get(callee)?;
    for _ in 0..4 {
        operation_index(reader)?;
    }
    need(
        reader.u16()? == 1 && reader.u32()? == OCCURRENCES,
        "N1 dictionary plan qualified link count",
    )?;
    for occurrence in 1..=OCCURRENCES {
        let reuse = occurrence > 1;
        let variant = usize::from(reuse);
        let previous = reuse.then_some(occurrence - 1);
        need(
            reader.u32()? == occurrence && usize::from(reader.byte()?) == variant + 1,
            "N1 dictionary plan qualified occurrence",
        )?;
        need(
            reader.option(Reader::u32)? == previous
                && reader.u32()? == occurrence
                && reader.u32()? == occurrence
                && reader.u32()? == occurrence + 2,
            "N1 dictionary plan qualified generations",
        )?;
        for (position, cut) in cuts.qualified[variant].iter().enumerate() {
            let publication = position + 1 == QUALIFIED_CUTS;
            let state = match (reuse, publication) {
                (false, _) => 0,
                (true, false) => 1,
                (true, true) => 2,
            };
            need(
                reader.u32()? == cut.index
                    && reader.tag(0, 2)? == state
                    && reader.u32()? == previous.unwrap_or(0)
                    && reader.option(Reader::u32)?.is_none()
                    && reader.option(Reader::u32)? == publication.then_some(occurrence),
                "N1 dictionary plan qualified failed cut",
            )?;
        }
    }
    reader.closed()
}

fn depth_sites(reader: &mut Reader<'_, '_>, cuts: &Cuts) -> Result<()> {
    let count = reader.count(64)?;
    let mut found = 0;
    let all_cuts = cuts.common.iter().chain(cuts.qualified.iter().flatten());
    for cut in all_cuts {
        (reader.charge)(1)?;
        let (kind, offset) = match cut.meter {
            2 => (1, 84),
            3 => (2, 92),
            _ => continue,
        };
        need(
            cut.operation != QUALIFIED
                && found < count
                && reader.u32()? == cut.operation
                && reader.u32()? == cut.index
                && reader.byte()? == kind
                && reader.u32()? == offset,
            "N1 dictionary plan depth site",
        )?;
        found += 1;
    }
    need(found == count, "N1 dictionary plan depth site count")?;
    reader.closed()
}

fn suffix(reader: &mut Reader<'_, '_>, cut: Cut, qualified: bool) -> Result<()> {
    need(
        reader.u32()? == cut.operation && reader.u32()? == cut.index && reader.byte()? == cut.meter,
        "N1 dictionary plan suffix identity",
    )?;
    let storage = reader.option(Reader::u16)?;
    need(
        storage.is_none() || cut.meter == 4,
        "N1 dictionary plan suffix storage ordinal",
    )?;
    reader.u32()?;
    let steps = reader.count(4)?;
    need(
        steps != 0 && (!qualified || steps == 3),
        "N1 dictionary plan suffix count",
    )?;
    for position in 0..steps {
        let step = template_step(reader, steps)?;
        if qualified {
            let expected = [
                Step {
                    kind: 13,
                    condition: 3,
                    meter: cut.meter,
                },
                Step {
                    kind: 6,
                    condition: 3,
                    meter: 0,
                },
                Step {
                    kind: 14,
                    condition: 3,
                    meter: 0,
                },
            ];
            need(
                step == expected[position],
                "N1 dictionary plan qualified suffix step",
            )?;
        }
    }
    Ok(())
}

fn suffixes(
    ordinary: &mut Reader<'_, '_>,
    qualified: &mut Reader<'_, '_>,
    cuts: &Cuts,
) -> Result<()> {
    need(
        ordinary.count(COMMON_CUTS)? == COMMON_CUTS,
        "N1 dictionary plan ordinary suffix count",
    )?;
    for &cut in &cuts.common {
        suffix(ordinary, cut, false)?;
    }
    ordinary.closed()?;
    for (index, variant) in cuts.qualified.iter().enumerate() {
        need(
            qualified.count(2)? == index + 1 && qualified.count(QUALIFIED_CUTS)? == QUALIFIED_CUTS,
            "N1 dictionary plan qualified suffix group",
        )?;
        for &cut in variant {
            suffix(qualified, cut, true)?;
        }
    }
    qualified.closed()
}

fn geometry_body(reader: &mut Reader<'_, '_>) -> Result<()> {
    for _ in 0..reader.tag(0, 2)? {
        // The closed vector domain has no reference or recursion tag.
        reader.tag(1, 6)?;
        let mut fields = [0; 5];
        for field in &mut fields {
            *field = u32::try_from(reader.uleb()?)
                .map_err(|_| invalid("N1 dictionary plan geometry field width"))?;
        }
        let [_, before_len, before_capacity, after_len, after_capacity] = fields;
        let unit = reader.uleb()?;
        let grows = reader.tag(0, 1)? == 1;
        need(
            before_len <= before_capacity
                && after_len <= after_capacity
                && unit != 0
                && u64::from(before_capacity).checked_mul(unit).is_some()
                && u64::from(after_capacity).checked_mul(unit).is_some()
                && grows == (after_capacity > before_capacity),
            "N1 dictionary plan geometry capacity",
        )?;
    }
    reader.uleb()?; // Current logical bytes.
    reader.uleb()?; // Prospective logical bytes.
    for _ in 0..3 {
        u32::try_from(reader.uleb()?).map_err(|_| invalid("N1 dictionary plan live width"))?;
    }
    reader.uleb()?; // Effective storage limit.
    reader.tag(0, 1)?;
    reader.tag(0, 1)?;
    reader.tag(1, 7)?;
    reader.closed()
}

fn geometry<'bytes, 'budget>(
    dictionary: &mut Reader<'bytes, '_>,
    keys: &mut Reader<'bytes, '_>,
    budget: &'budget Budget<'_, '_, '_>,
) -> Result<Buffer<'budget, GeometryRow<'bytes>>> {
    let body_count = usize::from(dictionary.u16()?);
    let key_count = usize::from(keys.u16()?);
    need(
        body_count != 0 && body_count <= key_count && key_count <= MAX_ROWS,
        "N1 dictionary plan geometry count",
    )?;
    // Possibility bounds before allocation, including each entry's framing.
    need(
        body_count <= dictionary.remaining() / 12 && key_count <= keys.remaining() / 6,
        "N1 dictionary plan geometry extent",
    )?;
    let mut bodies = budget.buffer(body_count)?;
    let mut previous: &[u8] = &[];
    for _ in 0..body_count {
        let length = usize::from(dictionary.u16()?);
        need(
            (10..=188).contains(&length),
            "N1 dictionary plan geometry body length",
        )?;
        let mut body = dictionary.sub(length)?;
        geometry_body(&mut body)?;
        budget.work(previous.len().min(length) + 1)?;
        need(previous < body.bytes, "N1 dictionary plan dictionary order")?;
        bodies.push(body.bytes)?;
        previous = body.bytes;
    }
    dictionary.closed()?;

    let mut used = budget.buffer(body_count)?;
    for _ in 0..body_count {
        used.push(false)?;
    }
    let mut rows = budget.buffer(key_count)?;
    // A storage-cut ordinal is local to one operation occurrence. The
    // profile has no recursive occurrence of an operation. Cross-operation
    // ordering is checked against the independently retained source walk.
    let mut last = [(0_u32, 0_u16); OPERATIONS as usize];
    let mut used_count = 0;
    for _ in 0..key_count {
        let start = keys.at;
        let operation = u32::try_from(keys.uleb()?)
            .map_err(|_| invalid("N1 dictionary plan geometry operation width"))?;
        let occurrence = u32::try_from(keys.uleb()?)
            .map_err(|_| invalid("N1 dictionary plan occurrence width"))?;
        let cut_ordinal = u16::try_from(keys.uleb()?)
            .map_err(|_| invalid("N1 dictionary plan geometry ordinal width"))?;
        let key_bytes = &keys.bytes[start..keys.at];
        need(
            operation < OPERATIONS && (1..=OCCURRENCES + 1).contains(&occurrence),
            "N1 dictionary plan geometry key bounds",
        )?;
        let previous = &mut last[operation as usize];
        need(
            (occurrence > previous.0 && cut_ordinal == 0)
                || (occurrence == previous.0 && previous.1.checked_add(1) == Some(cut_ordinal)),
            "N1 dictionary plan geometry key order",
        )?;
        *previous = (occurrence, cut_ordinal);
        need(keys.byte()? == 9, "N1 dictionary plan reference domain")?;
        let reference = usize::from(keys.u16()?);
        let body = *bodies
            .as_slice()
            .get(reference)
            .ok_or_else(|| invalid("N1 dictionary plan reference index"))?;
        let flag = &mut used.as_mut_slice()[reference];
        used_count += usize::from(!*flag);
        *flag = true;
        rows.push(GeometryRow {
            operation,
            occurrence,
            cut_ordinal,
            key_bytes,
            body,
        })?;
    }
    keys.closed()?;
    need(
        used_count == body_count,
        "N1 dictionary plan unused dictionary body",
    )?;
    Ok(rows)
}

fn maxima(reader: &mut Reader<'_, '_>) -> Result<()> {
    // Only published structural ceilings are checked here. The independent
    // source validator recomputes and compares the actual eight maxima.
    for maximum in [u32::MAX, u32::MAX, u32::MAX, 16, 16_384, 8, 4, OCCURRENCES] {
        let value = reader.u32()?;
        need(
            value != 0 && value <= maximum,
            "N1 dictionary plan static maxima",
        )?;
    }
    reader.closed()
}

pub(super) fn decode<'bytes, 'budget>(
    bytes: &'bytes [u8],
    cap: usize,
    budget: &'budget Budget<'_, '_, '_>,
) -> Result<Decoded<'bytes, 'budget>> {
    let charge = |work| budget.work(work);
    let sections = frames(bytes, cap, &charge)?;
    let reader = |tag: usize| Reader::new(sections[tag - 1], &charge);
    association(&mut reader(1))?;
    let catalog = source_tables(&mut reader(2))?;
    let functions = functions(&mut reader(3), &catalog)?;
    edges(&mut reader(4), &functions)?;
    let cuts = operations(&mut reader(5), &catalog, &functions)?;
    links(&mut reader(6), &catalog, &functions, &cuts)?;
    relationships(&mut reader(7))?;
    depth_sites(&mut reader(8), &cuts)?;
    let geometry = geometry(&mut reader(9), &mut reader(10), budget)?;
    suffixes(&mut reader(11), &mut reader(12), &cuts)?;
    maxima(&mut reader(13))?;
    Ok(Decoded { sections, geometry })
}
