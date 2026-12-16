//! Private structural codec for the selected root-3 BWN1PLAN v2 profile.
//! A parsed object carries no original approval. Its static and dynamic
//! content must be compared with independently derived original source facts.

use std::{cmp::Ordering, slice};

use super::{
    canonical::Writer,
    carrier::SCHEDULE,
    compute_join_budget::{Budget, Buffer},
    trap_plan_static::metered_hash,
};
use crate::execution::{ErrorKind, ExecutionError};

pub(super) const CAP: usize = 65_536;
const PREFIX: usize = 21;
const FRAME_HEADER: usize = 5;
const FRAMES: usize = 9;
const MAX_ATOMS: usize = 1024;
const MAX_ATOM_WIDTH: usize = 96;
const MAX_LIST: usize = 4096;
const MAX_DEPTH: usize = 20;
const OPERATIONS: u32 = 18;
const SOURCE_BYTES: u32 = 947;
const CLOSURE: [u32; 3] = [3, 0, 1];

fn malformed() -> ExecutionError {
    ExecutionError::integrity("N1 trap plan malformed or noncanonical")
}

fn correspondence() -> ExecutionError {
    ExecutionError::integrity("N1 trap plan original source correspondence")
}

fn limit() -> ExecutionError {
    ExecutionError::new(
        ErrorKind::ConfiguredLimit("N1 trap plan aggregate"),
        super::super::START,
    )
}

fn require(value: bool) -> Result<(), ExecutionError> {
    if value {
        Ok(())
    } else {
        Err(malformed())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Token {
    Null,
    Bool(bool),
    Int(i128),
    Atom(&'static str),
    List(u16),
    Map(u16),
    Key(&'static str),
}

pub(super) struct Encoded<'b> {
    bytes: Buffer<'b, u8>,
    digest: [u8; 32],
}

impl Encoded<'_> {
    pub(super) fn bytes(&self) -> &[u8] {
        self.bytes.as_slice()
    }

    pub(super) fn digest(&self) -> [u8; 32] {
        self.digest
    }
}

fn atom_position(
    budget: &Budget<'_, '_, '_>,
    entries: &[&str],
    atom: &str,
) -> Result<Result<usize, usize>, ExecutionError> {
    let (mut low, mut high) = (0, entries.len());
    while low < high {
        let mid = low + (high - low) / 2;
        budget.work(1 + atom.len().min(entries[mid].len()))?;
        match entries[mid].cmp(atom) {
            Ordering::Less => low = mid + 1,
            Ordering::Greater => high = mid,
            Ordering::Equal => return Ok(Ok(mid)),
        }
    }
    Ok(Err(low))
}

fn canonical_atoms<'b>(
    budget: &'b Budget<'_, '_, '_>,
    trees: [&[Token]; 2],
) -> Result<Buffer<'b, &'static str>, ExecutionError> {
    let mut atoms = budget.buffer::<&'static str>(MAX_ATOMS)?;
    for token in trees.into_iter().flatten() {
        budget.work(1)?;
        let (Token::Atom(atom) | Token::Key(atom)) = *token else {
            continue;
        };
        if let Err(insertion) = atom_position(budget, atoms.as_slice(), atom)? {
            budget.work(atom.len() + 1)?;
            require(
                (1..=MAX_ATOM_WIDTH).contains(&atom.len())
                    && atom.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
                    && atoms.len() < MAX_ATOMS,
            )?;
            atoms.push(atom)?;
            budget.work(atoms.len() - insertion)?;
            atoms.as_mut_slice()[insertion..].rotate_right(1);
        }
    }
    require(atoms.len() != 0)?;
    Ok(atoms)
}

fn write_atom_index(
    writer: &mut Writer<'_>,
    budget: &Budget<'_, '_, '_>,
    atoms: &[&str],
    atom: &str,
) -> Result<usize, ExecutionError> {
    let index = atom_position(budget, atoms, atom)?.map_err(|_| malformed())?;
    writer.u16(u16::try_from(index).map_err(|_| malformed())?)?;
    Ok(index)
}

fn write_signed(writer: &mut Writer<'_>, value: i128) -> Result<(), ExecutionError> {
    writer.work(1)?;
    let mut value = ((value as u128) << 1) ^ ((value >> 127) as u128);
    loop {
        writer.work(1)?;
        let bits = (value & 0x7f) as u8;
        value >>= 7;
        writer.byte(bits | if value == 0 { 0 } else { 0x80 })?;
        if value == 0 {
            return Ok(());
        }
    }
}

fn write_value(
    writer: &mut Writer<'_>,
    budget: &Budget<'_, '_, '_>,
    atoms: &[&str],
    tokens: &mut slice::Iter<'_, Token>,
    depth: usize,
) -> Result<(), ExecutionError> {
    writer.work(1)?;
    require(depth <= MAX_DEPTH)?;
    match *tokens.next().ok_or_else(malformed)? {
        Token::Null => writer.byte(0),
        Token::Bool(false) => writer.byte(1),
        Token::Bool(true) => writer.byte(2),
        Token::Int(value) => {
            writer.byte(3)?;
            write_signed(writer, value)
        }
        Token::Atom(atom) => {
            writer.byte(4)?;
            write_atom_index(writer, budget, atoms, atom).map(|_| ())
        }
        Token::List(count) => {
            require(usize::from(count) <= MAX_LIST)?;
            writer.byte(5)?;
            writer.u16(count)?;
            for _ in 0..count {
                write_value(writer, budget, atoms, tokens, depth + 1)?;
            }
            Ok(())
        }
        Token::Map(count) => {
            require(usize::from(count) <= MAX_ATOMS)?;
            writer.byte(6)?;
            writer.u16(count)?;
            let mut previous = None;
            for _ in 0..count {
                writer.work(1)?;
                let Token::Key(key) = *tokens.next().ok_or_else(malformed)? else {
                    return Err(malformed());
                };
                let index = atom_position(budget, atoms, key)?.map_err(|_| malformed())?;
                require(previous.map_or(true, |prior| index > prior))?;
                previous = Some(index);
                writer.u16(u16::try_from(index).map_err(|_| malformed())?)?;
                write_value(writer, budget, atoms, tokens, depth + 1)?;
            }
            Ok(())
        }
        Token::Key(_) => Err(malformed()),
    }
}

fn write_tree(
    writer: &mut Writer<'_>,
    budget: &Budget<'_, '_, '_>,
    atoms: &[&str],
    tokens: &[Token],
) -> Result<(), ExecutionError> {
    let mut iter = tokens.iter();
    write_value(writer, budget, atoms, &mut iter, 0)?;
    require(iter.as_slice().is_empty())
}

fn aggregate(lengths: [usize; FRAMES], cap: usize) -> Result<usize, ExecutionError> {
    if !(PREFIX..=CAP).contains(&cap) {
        return Err(limit());
    }
    lengths.into_iter().try_fold(PREFIX, |sum, length| {
        require(length != 0)?;
        sum.checked_add(FRAME_HEADER)
            .and_then(|sum| sum.checked_add(length))
            .filter(|sum| *sum <= cap)
            .ok_or_else(limit)
    })
}

/// The static callback provides canonical leaves from the live source. This
/// function never supplies source expectations or a retained approval.
pub(super) fn encode<'b>(
    budget: &'b Budget<'_, '_, '_>,
    cap: usize,
    paths: &[Token],
    maxima: &[Token],
    static_frame: impl Fn(u8, &mut Writer<'_>) -> Result<(), ExecutionError>,
) -> Result<Encoded<'b>, ExecutionError> {
    budget.work(1)?;
    if !(PREFIX..=CAP).contains(&cap) {
        return Err(limit());
    }
    let atoms = canonical_atoms(budget, [paths, maxima])?;
    let write_frame = |tag: u8, writer: &mut Writer<'_>| match tag {
        1..=6 => static_frame(tag, writer),
        7 => {
            writer.u16(u16::try_from(atoms.len()).map_err(|_| malformed())?)?;
            for atom in atoms.as_slice() {
                writer.work(atom.len())?;
                writer.byte(u8::try_from(atom.len()).map_err(|_| malformed())?)?;
                writer.bytes(atom.as_bytes())?;
            }
            Ok(())
        }
        8 => write_tree(writer, budget, atoms.as_slice(), paths),
        9 => write_tree(writer, budget, atoms.as_slice(), maxima),
        _ => Err(malformed()),
    };
    let work = |units| budget.work(units);
    let mut lengths = [0; FRAMES];
    for (index, length) in lengths.iter_mut().enumerate() {
        let mut discard = |_: &[u8]| Ok(());
        let mut writer = Writer::streaming_metered(&mut discard, &work);
        write_frame((index + 1) as u8, &mut writer)?;
        *length = writer.offset()?;
    }
    budget.work(FRAMES + 1)?;
    let total = aggregate(lengths, cap)?;
    let mut output = budget.buffer::<u8>(total)?;
    {
        let mut sink = |data: &[u8]| output.extend_from_slice(data);
        let mut writer = Writer::streaming_metered(&mut sink, &work);
        writer.bytes(b"BWN1PLAN")?;
        writer.u32(2)?;
        writer.u32(3)?;
        writer.index(total)?;
        writer.byte(FRAMES as u8)?;
        for (index, length) in lengths.into_iter().enumerate() {
            let tag = (index + 1) as u8;
            writer.byte(tag)?;
            writer.index(length)?;
            let start = writer.offset()?;
            write_frame(tag, &mut writer)?;
            require(writer.offset()?.checked_sub(start) == Some(length))?;
        }
        require(writer.offset()? == total)?;
    }
    budget.work(1)?;
    require(output.len() == total)?;
    let digest = metered_hash(budget, |writer| writer.bytes(output.as_slice()))?;
    budget.work(32)?;
    Ok(Encoded {
        bytes: output,
        digest,
    })
}

// A cursor only borrows its bounded input. The work callback permits small
// focused tests with no construction attempt.
type Work<'a> = dyn Fn(usize) -> Result<(), ExecutionError> + 'a;

struct Read<'w, 'm> {
    left: &'w [u8],
    work: &'m Work<'m>,
}

impl<'w, 'm> Read<'w, 'm> {
    fn new(left: &'w [u8], work: &'m Work<'m>) -> Self {
        Self { left, work }
    }

    fn take(&mut self, size: usize) -> Result<&'w [u8], ExecutionError> {
        (self.work)(size.checked_add(1).ok_or_else(malformed)?)?;
        self.region(size)
    }

    // Used for an enclosing region slice whose individual reads are paid by
    // its subcursor. No bytes are inspected by splitting the region.
    fn region(&mut self, size: usize) -> Result<&'w [u8], ExecutionError> {
        (self.work)(1)?;
        require(size <= self.left.len())?;
        let (slice, left) = self.left.split_at(size);
        self.left = left;
        Ok(slice)
    }

    fn closed(&self) -> Result<(), ExecutionError> {
        (self.work)(1)?;
        require(self.left.is_empty())
    }

    fn byte(&mut self) -> Result<u8, ExecutionError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, ExecutionError> {
        let array = self.take(2)?.try_into().map_err(|_| malformed())?;
        Ok(u16::from_le_bytes(array))
    }

    fn u32(&mut self) -> Result<u32, ExecutionError> {
        let array = self.take(4)?.try_into().map_err(|_| malformed())?;
        Ok(u32::from_le_bytes(array))
    }

    fn i64(&mut self) -> Result<i64, ExecutionError> {
        let array = self.take(8)?.try_into().map_err(|_| malformed())?;
        Ok(i64::from_le_bytes(array))
    }

    fn u64(&mut self) -> Result<u64, ExecutionError> {
        let array = self.take(8)?.try_into().map_err(|_| malformed())?;
        Ok(u64::from_le_bytes(array))
    }

    fn tag(&mut self, first: u8, last: u8) -> Result<u8, ExecutionError> {
        let value = self.byte()?;
        require((first..=last).contains(&value))?;
        Ok(value)
    }

    fn count(&mut self, maximum: u32) -> Result<u32, ExecutionError> {
        let value = self.u32()?;
        require(value <= maximum)?;
        Ok(value)
    }

    fn exact(&mut self, expected: u32) -> Result<(), ExecutionError> {
        require(self.u32()? == expected)
    }

    fn optional_index(&mut self, maximum: u32) -> Result<Option<u32>, ExecutionError> {
        if self.tag(0, 1)? == 0 {
            Ok(None)
        } else {
            self.count(maximum).map(Some)
        }
    }

    fn signed(&mut self) -> Result<i128, ExecutionError> {
        let mut code = 0_u128;
        for group in 0..19 {
            let byte = self.byte()?;
            if group == 18 {
                require(byte <= 3)?;
            }
            code |= u128::from(byte & 127) << (7 * group);
            if byte & 128 == 0 {
                require(group == 0 || byte != 0)?;
                return Ok(((code >> 1) as i128) ^ -((code & 1) as i128));
            }
        }
        Err(malformed())
    }
}

fn framing<'w>(
    bytes: &'w [u8],
    cap: usize,
    work: &Work<'_>,
) -> Result<[&'w [u8]; FRAMES], ExecutionError> {
    work(1)?;
    if !(PREFIX..=CAP).contains(&cap) || bytes.len() > cap {
        return Err(limit());
    }
    let mut read = Read::new(bytes, work);
    require(read.take(8)? == b"BWN1PLAN")?;
    read.exact(2)?;
    read.exact(3)?;
    read.exact(u32::try_from(bytes.len()).map_err(|_| malformed())?)?;
    require(read.byte()? == FRAMES as u8)?;
    let mut frames = [&[][..]; FRAMES];
    for (index, slot) in frames.iter_mut().enumerate() {
        require(read.byte()? == (index + 1) as u8)?;
        let length = read.u32()? as usize;
        require(length > 0 && length <= read.left.len().saturating_sub((FRAMES - index - 1) * 5))?;
        *slot = read.region(length)?;
    }
    read.closed()?;
    Ok(frames)
}

fn association(reader: &mut Read<'_, '_>) -> Result<(), ExecutionError> {
    reader.take(64)?;
    require(reader.take(3)? == [1, 2, 1])?;
    for unit in SCHEDULE {
        require(reader.u64()? == unit)?;
    }
    Ok(())
}

fn span(reader: &mut Read<'_, '_>) -> Result<(), ExecutionError> {
    require(reader.u32()? != 0)?;
    require(reader.u32()? != 0)?;
    let start = reader.count(SOURCE_BYTES)?;
    let end = reader.count(SOURCE_BYTES)?;
    require(start < end)
}

fn value_type(reader: &mut Read<'_, '_>) -> Result<(), ExecutionError> {
    match reader.tag(1, 3)? {
        2 => reader.count(2).map(|_| ()),
        3 => reader.exact(0),
        _ => Ok(()),
    }
}

fn static_types(reader: &mut Read<'_, '_>) -> Result<(), ExecutionError> {
    reader.exact(3)?;
    for expected in 0..3 {
        reader.exact(expected)?;
        let lower = reader.i64()?;
        require(lower <= reader.i64()?)?;
        span(reader)?;
    }
    reader.exact(1)?;
    reader.exact(0)?;
    span(reader)?;
    reader.exact(2)?;
    reader.exact(0)?;
    reader.exact(1)?;
    reader.exact(2)?;
    for field in 0..2 {
        reader.exact(field)?;
        reader.exact(0)?;
        value_type(reader)?;
        span(reader)?;
    }
    reader.exact(3)?;
    for local in 0..3 {
        reader.exact(local)?;
        require((2..=3).contains(&reader.u32()?))?;
        reader.tag(0, 1)?;
        value_type(reader)?;
        span(reader)?;
    }
    reader.exact(1)?;
    reader.exact(0)?;
    reader.exact(1)?;
    value_type(reader)?;
    span(reader)
}

fn expression(reader: &mut Read<'_, '_>, depth: usize) -> Result<(), ExecutionError> {
    require(depth <= 4)?;
    match reader.tag(1, 4)? {
        3 => {
            reader.count(2)?;
        }
        4 => reader.exact(0)?,
        _ => (),
    }
    span(reader)?;
    match reader.tag(1, 9)? {
        1 => {
            reader.tag(0, 1)?;
        }
        2 | 3 => {
            reader.i64()?;
        }
        4 => reader.exact(0)?,
        5 => {
            reader.count(2)?;
        }
        6 => {
            let scope = reader.tag(1, 2)?;
            reader.count(if scope == 1 { 0 } else { 2 })?;
            reader.exact(0)?;
            reader.count(1)?;
        }
        7 => {
            reader.exact(0)?;
            let mut fields = 0_u8;
            for _ in 0..reader.count(2)? {
                let field = 1 << reader.count(1)?;
                require(fields & field == 0)?;
                fields |= field;
                span(reader)?;
                expression(reader, depth + 1)?;
            }
        }
        8 => {
            require(CLOSURE.contains(&reader.u32()?))?;
            for _ in 0..reader.count(1)? {
                expression(reader, depth + 1)?;
            }
        }
        9 => {
            reader.tag(1, 4)?;
            expression(reader, depth + 1)?;
            expression(reader, depth + 1)?;
        }
        _ => return Err(malformed()),
    }
    Ok(())
}

fn functions(reader: &mut Read<'_, '_>) -> Result<(), ExecutionError> {
    reader.exact(3)?;
    for function in CLOSURE {
        reader.exact(function)?;
        reader.exact(0)?; // entry block
        reader.exact(1)?; // one block in each selected function
        reader.exact(0)?;
        reader.tag(1, 3)?;
        span(reader)?;
        for _ in 0..reader.count(5)? {
            let statement = reader.tag(1, 2)?;
            reader.count(2)?;
            if statement == 2 {
                reader.exact(0)?;
                reader.count(1)?;
                span(reader)?;
                span(reader)?;
            }
            span(reader)?;
            expression(reader, 1)?;
        }
        require(reader.byte()? == 3)?; // return, with no local CFG continuation
        expression(reader, 1)?;
    }
    Ok(())
}

fn operations(reader: &mut Read<'_, '_>) -> Result<(), ExecutionError> {
    reader.exact(OPERATIONS)?;
    let mut function_index = 0;
    let mut current_function = None;
    let mut next_site = 0;
    for operation in 0..OPERATIONS {
        let function = reader.u32()?;
        reader.exact(0)?;
        let statement = reader.optional_index(5)?;
        let role = reader.tag(1, 4)?;
        let site = reader.optional_index(OPERATIONS - 1)?;
        span(reader)?;
        let origin = reader.tag(1, 4)?;
        let has_expression = reader.tag(0, 1)? == 1;
        if has_expression {
            expression(reader, 1)?;
        }
        require((role == 4) == has_expression)?;
        if role == 1 {
            require(CLOSURE.get(function_index) == Some(&function))?;
            require(statement.is_none() && site.is_none() && origin == 1)?;
            function_index += 1;
            current_function = Some(function);
        } else {
            require(current_function == Some(function))?;
            require(statement.is_some() && site == Some(next_site) && origin != 1)?;
            next_site += 1;
        }
        let mut prior = operation;
        for _ in 0..reader.count(64)? {
            let child = reader.count(OPERATIONS - 1)?;
            require(child > prior)?;
            prior = child;
        }
    }
    require(function_index == CLOSURE.len())
}

fn relationships(reader: &mut Read<'_, '_>) -> Result<(), ExecutionError> {
    reader.exact(OPERATIONS)?;
    let mut seen = 0_u32;
    let mut previous = None;
    for index in 0..OPERATIONS {
        let operation = reader.count(OPERATIONS - 1)?;
        let parent = reader.u32()?;
        let ordinal = reader.u16()?;
        let arity = reader.u16()?;
        let continuation = reader.u32()?;
        let producer = reader.u32()?;
        let selected = reader.optional_index(0)?;
        (reader.work)(3)?;
        let bit = 1 << operation;
        require(seen & bit == 0 && selected.is_none())?;
        seen |= bit;
        if index == 0 {
            require(
                operation == 0
                    && parent == u32::MAX
                    && ordinal == u16::MAX
                    && arity == 0
                    && continuation == u32::MAX
                    && producer == u32::MAX,
            )?;
            continue;
        }
        require(
            parent < OPERATIONS
                && parent != operation
                && continuation == parent
                && producer < OPERATIONS,
        )?;
        if ordinal == u16::MAX {
            require(arity == 0)?;
        } else {
            require(parent == producer && (1..=2).contains(&arity) && ordinal < arity)?;
        }
        // The admitted structural walk emits each producer's direct operands
        // first, followed by its single no-operand contained relation.
        let key = (producer, ordinal);
        require(previous.map_or(true, |prior| prior < key))?;
        previous = Some(key);
    }
    Ok(())
}

fn structurally_check_leaves(
    frames: &[&[u8]; FRAMES],
    work: &Work<'_>,
) -> Result<(), ExecutionError> {
    for (index, frame) in frames[..6].iter().enumerate() {
        let mut reader = Read::new(frame, work);
        match index {
            0 => association(&mut reader)?,
            1 => static_types(&mut reader)?,
            2 => functions(&mut reader)?,
            3 => reader.exact(0)?, // no CFG edge in these one-block closures
            4 => operations(&mut reader)?,
            5 => relationships(&mut reader)?,
            _ => return Err(malformed()),
        }
        reader.closed()?;
    }
    Ok(())
}

fn read_atoms<'w, 'b>(
    reader: &mut Read<'w, '_>,
    budget: &'b Budget<'_, '_, '_>,
) -> Result<AtomTable<'w, 'b>, ExecutionError> {
    let count = usize::from(reader.u16()?);
    require((1..=MAX_ATOMS).contains(&count) && 2 * count <= reader.left.len())?;
    let mut values = budget.buffer::<&[u8]>(count)?;
    let mut previous = &[][..];
    for _ in 0..count {
        let width = usize::from(reader.tag(1, MAX_ATOM_WIDTH as u8)?);
        let atom = reader.take(width)?;
        budget.work(width + previous.len().min(width))?;
        require(previous < atom && atom.iter().all(|byte| (0x20..=0x7e).contains(byte)))?;
        previous = atom;
        values.push(atom)?;
    }
    reader.closed()?;
    Ok(AtomTable { values })
}

struct AtomTable<'w, 'b> {
    values: Buffer<'b, &'w [u8]>,
}

impl AtomTable<'_, '_> {
    fn len(&self) -> usize {
        self.values.len()
    }

    fn get(&self, index: usize) -> Result<&[u8], ExecutionError> {
        self.values
            .as_slice()
            .get(index)
            .copied()
            .ok_or_else(malformed)
    }
}

fn visit_value(
    reader: &mut Read<'_, '_>,
    atoms: usize,
    used: &mut [bool],
    depth: usize,
) -> Result<(), ExecutionError> {
    require(depth <= MAX_DEPTH)?;
    match reader.tag(0, 6)? {
        0..=2 => (),
        3 => {
            reader.signed()?;
        }
        4 => {
            let index = usize::from(reader.u16()?);
            require(index < atoms)?;
            used[index] = true;
        }
        5 => {
            let count = usize::from(reader.u16()?);
            require(count <= MAX_LIST && count <= reader.left.len())?;
            for _ in 0..count {
                visit_value(reader, atoms, used, depth + 1)?;
            }
        }
        6 => {
            let count = usize::from(reader.u16()?);
            require(count <= MAX_ATOMS && 3 * count <= reader.left.len())?;
            let mut previous = None;
            for _ in 0..count {
                let index = usize::from(reader.u16()?);
                require(index < atoms && previous.map_or(true, |prior| index > prior))?;
                previous = Some(index);
                used[index] = true;
                visit_value(reader, atoms, used, depth + 1)?;
            }
        }
        _ => return Err(malformed()),
    }
    Ok(())
}

// Closed root-3 outer records and inventories. The generic value reader
// checks all nested canonical encoding rules. A successful shape check does
// not establish that the rows actually derive from the retained original.
struct Proof<'w, 'm, 'a, 'b> {
    reader: Read<'w, 'm>,
    atoms: &'a AtomTable<'w, 'b>,
    used: &'a mut [bool],
}

impl Proof<'_, '_, '_, '_> {
    fn map(&mut self, count: u16) -> Result<(), ExecutionError> {
        require(self.reader.byte()? == 6 && self.reader.u16()? == count)
    }

    fn list(&mut self, count: u16) -> Result<(), ExecutionError> {
        require(self.reader.byte()? == 5 && self.reader.u16()? == count)
    }

    fn atom_reference(&mut self, expected: &[u8]) -> Result<(), ExecutionError> {
        let index = usize::from(self.reader.u16()?);
        let atom = self.atoms.get(index)?;
        (self.reader.work)(atom.len().min(expected.len()))?;
        require(atom == expected)?;
        self.used[index] = true;
        Ok(())
    }

    fn integer(&mut self, expected: i128) -> Result<(), ExecutionError> {
        require(self.reader.byte()? == 3 && self.reader.signed()? == expected)
    }

    fn values(&mut self, count: u16, depth: usize) -> Result<(), ExecutionError> {
        self.list(count)?;
        for _ in 0..count {
            visit_value(&mut self.reader, self.atoms.len(), self.used, depth + 1)?;
        }
        Ok(())
    }

    fn inventory(&mut self, name: &[u8], count: u16, depth: usize) -> Result<(), ExecutionError> {
        self.atom_reference(name)?;
        self.values(count, depth)
    }

    fn ordinal_rows(
        &mut self,
        name: &[u8],
        count: u16,
        width: u16,
        depth: usize,
    ) -> Result<(), ExecutionError> {
        self.atom_reference(name)?;
        self.list(count)?;
        for ordinal in 0..count {
            self.list(width)?;
            self.integer(i128::from(ordinal))?;
            for _ in 1..width {
                visit_value(&mut self.reader, self.atoms.len(), self.used, depth + 2)?;
            }
        }
        Ok(())
    }

    fn paths(&mut self) -> Result<(), ExecutionError> {
        self.map(9)?;
        self.atom_reference(b"conditional_success")?;
        self.map(3)?;
        self.inventory(b"guards", 1, 2)?;
        self.atom_reference(b"reachability")?;
        require(self.reader.byte()? == 4)?;
        self.atom_reference(b"ExcludedForExactFixture")?;
        self.inventory(b"tail", 6, 2)?;
        self.inventory(b"interference", 31, 1)?;
        self.atom_reference(b"lifecycle_bindings")?;
        self.map(1)?;
        self.atom_reference(b"nominal")?;
        self.map(4)?;
        self.inventory(b"fa2", 2, 3)?;
        self.inventory(b"fa3", 42, 3)?;
        self.inventory(b"failed_frontier", 32, 3)?;
        self.inventory(b"leaves", 3, 3)?;
        self.ordinal_rows(b"named_cases", 13, 9, 1)?;
        self.ordinal_rows(b"operation_facts", OPERATIONS as u16, 7, 1)?;
        self.atom_reference(b"paths")?;
        self.list(1)?;
        self.map(12)?;
        self.inventory(b"enqueues", 24, 3)?;
        self.inventory(b"final_rows", 6, 3)?;
        self.atom_reference(b"frontiers")?;
        self.integer(32)?;
        self.atom_reference(b"kind")?;
        self.integer(0)?;
        self.atom_reference(b"logical_storage_high_water")?;
        require(self.reader.byte()? == 3 && self.reader.signed()? >= 0)?;
        self.atom_reference(b"max_occupied")?;
        require(self.reader.byte()? == 3 && (0..=16).contains(&self.reader.signed()?))?;
        self.inventory(b"maxima", 8, 3)?;
        self.inventory(b"outcome", 4, 3)?;
        self.inventory(b"physical_activations", 137, 3)?;
        self.inventory(b"rows", 137, 3)?;
        self.inventory(b"selections", 22, 3)?;
        self.ordinal_rows(b"stops", 52, 9, 3)?;
        self.atom_reference(b"root")?;
        self.integer(3)?;
        self.inventory(b"sites", 14, 1)?;
        self.inventory(b"structural_only_interference", 5, 1)
    }

    fn maxima(&mut self) -> Result<(), ExecutionError> {
        self.map(3)?;
        self.inventory(b"depth_sites", 13, 1)?;
        self.inventory(b"lawful_maxima", 8, 1)?;
        self.inventory(b"maxima", 8, 1)
    }
}

/// A borrowed, structurally canonical object. No proof authority is
/// constructed by decoding.
pub(super) struct Decoded<'w, 'b> {
    frames: [&'w [u8]; FRAMES],
    atoms: AtomTable<'w, 'b>,
}

pub(super) fn decode<'w, 'b>(
    budget: &'b Budget<'_, '_, '_>,
    bytes: &'w [u8],
    cap: usize,
) -> Result<Decoded<'w, 'b>, ExecutionError> {
    let work = |units| budget.work(units);
    let frames = framing(bytes, cap, &work)?;
    structurally_check_leaves(&frames, &work)?;
    let atoms = read_atoms(&mut Read::new(frames[6], &work), budget)?;
    let mut used = budget.buffer::<bool>(atoms.len())?;
    for _ in 0..atoms.len() {
        used.push(false)?;
    }
    for (index, frame) in frames[7..].iter().enumerate() {
        let mut proof = Proof {
            reader: Read::new(frame, &work),
            atoms: &atoms,
            used: used.as_mut_slice(),
        };
        if index == 0 {
            proof.paths()?;
        } else {
            proof.maxima()?;
        }
        proof.reader.closed()?;
    }
    budget.work(atoms.len())?;
    require(used.as_slice().iter().all(|flag| *flag))?;
    Ok(Decoded { frames, atoms })
}

impl<'w> Decoded<'w, '_> {
    pub(super) fn frame(&self, tag: u8) -> Option<&'w [u8]> {
        self.frames.get(usize::from(tag.checked_sub(1)?)).copied()
    }

    /// The exact original closed schema is compared with type information
    /// intact. A well-formed but wrong tree never gains source authority.
    pub(super) fn compare_dynamic(
        &self,
        budget: &Budget<'_, '_, '_>,
        paths: &[Token],
        maxima: &[Token],
    ) -> Result<(), ExecutionError> {
        let work = |units| budget.work(units);
        for (tag, tokens) in [(8, paths), (9, maxima)] {
            let mut read = Read::new(self.frame(tag).ok_or_else(correspondence)?, &work);
            for token in tokens {
                budget.work(1)?;
                // Check missing tokens as a correspondence failure, leaving
                // all consumed-byte debits under the same attempt.
                if read.left.is_empty() {
                    return Err(correspondence());
                }
                let matched = match *token {
                    Token::Null => read.byte()? == 0,
                    Token::Bool(value) => read.byte()? == if value { 2 } else { 1 },
                    Token::Int(value) => read.byte()? == 3 && read.signed()? == value,
                    Token::List(count) => read.byte()? == 5 && read.u16()? == count,
                    Token::Map(count) => read.byte()? == 6 && read.u16()? == count,
                    Token::Atom(atom) => {
                        read.byte()? == 4 && self.match_atom(budget, &mut read, atom)?
                    }
                    Token::Key(atom) => self.match_atom(budget, &mut read, atom)?,
                };
                if !matched {
                    return Err(correspondence());
                }
            }
            if !read.left.is_empty() {
                return Err(correspondence());
            }
        }
        Ok(())
    }

    fn match_atom(
        &self,
        budget: &Budget<'_, '_, '_>,
        read: &mut Read<'_, '_>,
        atom: &str,
    ) -> Result<bool, ExecutionError> {
        let actual = self.atoms.get(usize::from(read.u16()?))?;
        budget.work(actual.len().min(atom.len()))?;
        Ok(actual == atom.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(_: usize) -> Result<(), ExecutionError> {
        Ok(())
    }

    #[test]
    fn trap_plan_structural_cap_rejects_oversized_and_checked_add_overflow() {
        let mut lengths = [1; FRAMES];
        lengths[0] = CAP - PREFIX - FRAMES * FRAME_HEADER - (FRAMES - 1);
        assert_eq!(aggregate(lengths, CAP).unwrap(), CAP);
        assert!(aggregate(lengths, CAP - 1).is_err());
        assert!(aggregate(lengths, CAP + 1).is_err());
        lengths[0] = usize::MAX;
        assert!(aggregate(lengths, CAP).is_err());
        lengths[0] = 0;
        assert!(aggregate(lengths, CAP).is_err());
    }

    #[test]
    fn trap_plan_structural_signed_values_are_minimal_and_bounded() {
        assert_eq!(Read::new(&[0], &work).signed().unwrap(), 0);
        assert_eq!(Read::new(&[1], &work).signed().unwrap(), -1);
        let mut maximum = [0xff; 19];
        maximum[0] = 0xfe;
        maximum[18] = 3;
        assert_eq!(Read::new(&maximum, &work).signed().unwrap(), i128::MAX);
        maximum[0] = 0xff;
        assert_eq!(Read::new(&maximum, &work).signed().unwrap(), i128::MIN);
        maximum[18] = 4;
        assert!(Read::new(&maximum, &work).signed().is_err());
        for data in [&[0x80, 0][..], &[0x81][..], &[0x80; 20][..]] {
            assert!(Read::new(data, &work).signed().is_err());
        }
    }

    #[test]
    fn trap_plan_structural_values_reject_noncanonical_tree_shapes() {
        let cases = [
            &[7][..],                     // no extension tags
            &[4, 2, 0],                   // out of range reference
            &[5, 0x01, 0x10],             // list count >4096
            &[5, 2, 0, 0],                // missing child
            &[6, 0, 8],                   // map count >1024
            &[6, 2, 0, 0, 0, 0, 0, 0, 0], // duplicate key
            &[6, 2, 0, 1, 0, 0, 0, 0, 0], // descending keys
            &[6, 2, 0, 0, 0, 0, 1, 0],    // missing value
        ];
        for bytes in cases {
            assert!(
                visit_value(&mut Read::new(bytes, &work), 2, &mut [false; MAX_ATOMS], 0).is_err()
            );
        }
        let mut bytes = [0; 3 * 21 + 1];
        for chunk in bytes[..3 * 21].chunks_exact_mut(3) {
            chunk.copy_from_slice(&[5, 1, 0]);
        }
        assert!(visit_value(&mut Read::new(&bytes, &work), 1, &mut [false; MAX_ATOMS], 0).is_err());
        let mut valid = Read::new(&[6, 2, 0, 0, 0, 1, 1, 0, 4, 1, 0], &work);
        let mut used = [false; MAX_ATOMS];
        visit_value(&mut valid, 2, &mut used, 0).unwrap();
        valid.closed().unwrap();
        assert_eq!(&used[..2], &[true, true]);
    }

    #[test]
    fn trap_plan_structural_framing_rejects_invalid_extent_and_other_roots() {
        let mut bytes = [0; PREFIX + FRAMES * (FRAME_HEADER + 1)];
        bytes[..8].copy_from_slice(b"BWN1PLAN");
        bytes[8] = 2;
        bytes[12] = 3;
        bytes[16] = bytes.len() as u8;
        bytes[20] = FRAMES as u8;
        for index in 0..FRAMES {
            let start = PREFIX + index * (FRAME_HEADER + 1);
            bytes[start] = (index + 1) as u8;
            bytes[start + 1] = 1;
        }
        assert_eq!(
            framing(&bytes, bytes.len(), &work).unwrap(),
            [&[0][..]; FRAMES]
        );
        assert!(framing(&bytes, bytes.len() - 1, &work).is_err());
        for (offset, value) in [
            (8, 1),
            (12, 2),
            (12, 4),
            (12, 6),
            (16, 0),
            (20, 8),
            (21, 2),
            (22, 0),
            (22, 255),
        ] {
            let mut corrupted = bytes;
            corrupted[offset] = value;
            assert!(framing(&corrupted, CAP, &work).is_err(), "offset {offset}");
        }
        assert!(framing(&bytes[..bytes.len() - 1], CAP, &work).is_err());
    }
}
