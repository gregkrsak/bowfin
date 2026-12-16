//! Frozen N1 independent expectation inputs; not interpreter observations.
//!
//! The coordinator must bind these values to the retained original approval,
//! contract, selected root, validated plan, full schedule and N1-TL1 identity
//! and independently reconcile the complete event/geometry ledger before entry.

pub const FIXTURE_SHA256: &str = "1c9a863981ec28467de4f1850ba797a6ad19652fb6613897d94ceae402d4fe42";
pub const SCHEDULE: [u64; 8] = [88, 136, 48, 64, 56, 24, 40, 48];
pub const SLOT_CAPACITY: u32 = 16;
pub const EVENT_CAPACITY: u32 = 16_384;
pub const EVENT_ENVELOPE: u32 = 15_271;
pub const EVENT_SLACK: u32 = 1_113;
pub const EVENT_BYTES: usize = 48;
pub const CARRIER_BYTES: usize = 787_552;

/// FA4 expectations derived from the approved source/cut schedule, not from
/// either engine. The pair is (successful call-depth max, successful
/// expression-depth max). This is only the focused discriminating subset;
/// missing fixed rows are not permission to infer a value from an observation.
///
/// Source/cut derivation: compute and trap reach their root's `seed()` call
/// at expression depth 1 before trying the second call frame; wide_trap
/// reaches `wide_seed()` beneath subtraction at expression depth 2 before
/// that same frame attempt. `short` never enters its skipped right operand.
/// With expression limit 1, compute and trap have already entered `seed`
/// before record-field evaluation tries depth 2, whereas `short` and
/// `wide_trap` reach a depth-2 child before any nested call. Fuel 3 reaches
/// but cannot charge short's left literal; fuel 7 reaches but cannot charge
/// wide_trap's right literal after returning from wide_seed. Both wide storage
/// publication neighbors are later than the two successful depth-2 cuts.
/// These source-derived expectations are not execution evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DepthExpectation {
    pub root: &'static str,
    pub dimension: &'static str,
    pub endpoint: u64,
    pub call: u32,
    pub expression: u32,
}
pub const FA4_DEPTH_EXPECTATIONS: &[DepthExpectation] = &[
    DepthExpectation {
        root: "compute",
        dimension: "call_depth",
        endpoint: 1,
        call: 1,
        expression: 1,
    },
    DepthExpectation {
        root: "trap",
        dimension: "call_depth",
        endpoint: 1,
        call: 1,
        expression: 1,
    },
    DepthExpectation {
        root: "wide_trap",
        dimension: "call_depth",
        endpoint: 1,
        call: 1,
        expression: 2,
    },
    DepthExpectation {
        root: "short",
        dimension: "call_depth",
        endpoint: 1,
        call: 1,
        expression: 2,
    },
    DepthExpectation {
        root: "short",
        dimension: "call_depth",
        endpoint: 2,
        call: 1,
        expression: 2,
    },
    DepthExpectation {
        root: "compute",
        dimension: "expression_depth",
        endpoint: 1,
        call: 2,
        expression: 1,
    },
    DepthExpectation {
        root: "trap",
        dimension: "expression_depth",
        endpoint: 1,
        call: 2,
        expression: 1,
    },
    DepthExpectation {
        root: "short",
        dimension: "expression_depth",
        endpoint: 1,
        call: 1,
        expression: 1,
    },
    DepthExpectation {
        root: "wide_trap",
        dimension: "expression_depth",
        endpoint: 1,
        call: 1,
        expression: 1,
    },
    DepthExpectation {
        root: "wide_trap",
        dimension: "storage",
        endpoint: 951,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "wide_trap",
        dimension: "storage",
        endpoint: 952,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "short",
        dimension: "fuel",
        endpoint: 3,
        call: 1,
        expression: 1,
    },
    DepthExpectation {
        root: "wide_trap",
        dimension: "fuel",
        endpoint: 7,
        call: 2,
        expression: 2,
    },
    // The nominal endpoint in each existing one-dimensional FC6 row has
    // the same independently frozen successful-depth pair as that root's
    // nominal execution. These supplement checks on existing rows only.
    DepthExpectation {
        root: "compute",
        dimension: "call_depth",
        endpoint: 2,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "trap",
        dimension: "call_depth",
        endpoint: 2,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "wide_trap",
        dimension: "call_depth",
        endpoint: 2,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "compute",
        dimension: "expression_depth",
        endpoint: 2,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "trap",
        dimension: "expression_depth",
        endpoint: 2,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "short",
        dimension: "expression_depth",
        endpoint: 2,
        call: 1,
        expression: 2,
    },
    DepthExpectation {
        root: "wide_trap",
        dimension: "expression_depth",
        endpoint: 2,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "compute",
        dimension: "fuel",
        endpoint: 1_675,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "trap",
        dimension: "fuel",
        endpoint: 18,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "short",
        dimension: "fuel",
        endpoint: 4,
        call: 1,
        expression: 2,
    },
    DepthExpectation {
        root: "wide_trap",
        dimension: "fuel",
        endpoint: 8,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "compute",
        dimension: "storage",
        endpoint: 1_328,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "trap",
        dimension: "storage",
        endpoint: 1_264,
        call: 2,
        expression: 2,
    },
    DepthExpectation {
        root: "short",
        dimension: "storage",
        endpoint: 544,
        call: 1,
        expression: 2,
    },
];
/// Separate focused control: wide_trap passes call-depth 2 before its
/// frame/parameter reserve fails 632 -> 720. Not an extra FC6 matrix row.
pub const FA4_WIDE_719_CONTROL: DepthExpectation = DepthExpectation {
    root: "wide_trap",
    dimension: "storage_control",
    endpoint: 719,
    call: 2,
    expression: 2,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    ReturnState { x: i64, left: i64 },
    ReturnBool(bool),
    RangeTrap(i128),
    FuelLimit,
    CallDepthLimit,
    ExpressionDepthLimit,
    WorkingStorageLimit,
    InvalidLimit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nominal {
    pub root: &'static str,
    pub function_id: u32,
    pub closure: &'static [u32],
    pub static_ops: u32,
    pub outcome: Outcome,
    pub fuel: u64,
    pub call_depth: u32,
    pub expression_depth: u32,
    pub logical_storage: u64,
    pub reached: u32,
    pub cuts: u32,
    pub generations: u32,
    /// Conservative bound, not an instruction to emit this many events.
    pub event_bound: u32,
}

pub const NOMINAL: [Nominal; 4] = [
    Nominal {
        root: "compute",
        function_id: 2,
        closure: &[2, 0, 1],
        static_ops: 40,
        outcome: Outcome::ReturnState { x: 140, left: 0 },
        fuel: 1_675,
        call_depth: 2,
        expression_depth: 2,
        logical_storage: 1_328,
        reached: 1_675,
        cuts: 4_258,
        generations: 1_222,
        event_bound: 15_266,
    },
    Nominal {
        root: "trap",
        function_id: 3,
        closure: &[3, 0, 1],
        static_ops: 18,
        outcome: Outcome::RangeTrap(1_002),
        fuel: 18,
        call_depth: 2,
        expression_depth: 2,
        logical_storage: 1_264,
        reached: 18,
        cuts: 52,
        generations: 11,
        event_bound: 160,
    },
    Nominal {
        root: "short",
        function_id: 4,
        closure: &[4, 1],
        static_ops: 13,
        outcome: Outcome::ReturnBool(false),
        fuel: 4,
        call_depth: 1,
        expression_depth: 2,
        logical_storage: 544,
        reached: 4,
        cuts: 14,
        generations: 3,
        event_bound: 44,
    },
    Nominal {
        root: "wide_trap",
        function_id: 6,
        closure: &[6, 5],
        static_ops: 8,
        outcome: Outcome::RangeTrap(-9_223_372_036_854_775_809_i128),
        fuel: 8,
        call_depth: 2,
        expression_depth: 2,
        logical_storage: 952,
        reached: 8,
        cuts: 24,
        generations: 4,
        event_bound: 69,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FuelNeighbor {
    pub root: &'static str,
    pub fuel: u64,
    pub outcome: Outcome,
    /// Actual root-local State, when the specification requires one.
    pub retained_state: Option<(i64, i64)>,
    pub delivered: bool,
}

pub const FUEL_NEIGHBORS: [FuelNeighbor; 12] = [
    FuelNeighbor {
        root: "compute",
        fuel: 26,
        outcome: Outcome::FuelLimit,
        retained_state: Some((10, 64)),
        delivered: false,
    },
    FuelNeighbor {
        root: "compute",
        fuel: 27,
        outcome: Outcome::FuelLimit,
        retained_state: Some((13, 64)),
        delivered: false,
    },
    FuelNeighbor {
        root: "compute",
        fuel: 31,
        outcome: Outcome::FuelLimit,
        retained_state: Some((13, 64)),
        delivered: false,
    },
    FuelNeighbor {
        root: "compute",
        fuel: 32,
        outcome: Outcome::FuelLimit,
        retained_state: Some((13, 63)),
        delivered: false,
    },
    FuelNeighbor {
        root: "compute",
        fuel: 1_674,
        outcome: Outcome::FuelLimit,
        retained_state: Some((140, 0)),
        delivered: false,
    },
    FuelNeighbor {
        root: "compute",
        fuel: 1_675,
        outcome: Outcome::ReturnState { x: 140, left: 0 },
        retained_state: None,
        delivered: true,
    },
    FuelNeighbor {
        root: "trap",
        fuel: 17,
        outcome: Outcome::FuelLimit,
        retained_state: Some((11, 64)),
        delivered: false,
    },
    FuelNeighbor {
        root: "trap",
        fuel: 18,
        outcome: Outcome::RangeTrap(1_002),
        retained_state: Some((11, 64)),
        delivered: false,
    },
    FuelNeighbor {
        root: "short",
        fuel: 3,
        outcome: Outcome::FuelLimit,
        retained_state: None,
        delivered: false,
    },
    FuelNeighbor {
        root: "short",
        fuel: 4,
        outcome: Outcome::ReturnBool(false),
        retained_state: None,
        delivered: true,
    },
    FuelNeighbor {
        root: "wide_trap",
        fuel: 7,
        outcome: Outcome::FuelLimit,
        retained_state: None,
        delivered: false,
    },
    FuelNeighbor {
        root: "wide_trap",
        fuel: 8,
        outcome: Outcome::RangeTrap(-9_223_372_036_854_775_809_i128),
        retained_state: None,
        delivered: false,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StorageNeighbor {
    pub root: &'static str,
    pub limit: u64,
    pub outcome: Outcome,
    pub retained_state: Option<(i64, i64)>,
}

pub const STORAGE_NEIGHBORS: [StorageNeighbor; 8] = [
    StorageNeighbor {
        root: "compute",
        limit: 1_327,
        outcome: Outcome::WorkingStorageLimit,
        retained_state: Some((10, 64)),
    },
    StorageNeighbor {
        root: "compute",
        limit: 1_328,
        outcome: Outcome::ReturnState { x: 140, left: 0 },
        retained_state: None,
    },
    StorageNeighbor {
        root: "trap",
        limit: 1_263,
        outcome: Outcome::WorkingStorageLimit,
        retained_state: Some((11, 64)),
    },
    StorageNeighbor {
        root: "trap",
        limit: 1_264,
        outcome: Outcome::RangeTrap(1_002),
        retained_state: Some((11, 64)),
    },
    StorageNeighbor {
        root: "short",
        limit: 543,
        outcome: Outcome::WorkingStorageLimit,
        retained_state: None,
    },
    StorageNeighbor {
        root: "short",
        limit: 544,
        outcome: Outcome::ReturnBool(false),
        retained_state: None,
    },
    StorageNeighbor {
        root: "wide_trap",
        limit: 951,
        outcome: Outcome::WorkingStorageLimit,
        retained_state: None,
    },
    StorageNeighbor {
        root: "wide_trap",
        limit: 952,
        outcome: Outcome::RangeTrap(-9_223_372_036_854_775_809_i128),
        retained_state: None,
    },
];

pub const WIDE_951_LEFT_STORAGE: u64 = 904;
pub const WIDE_951_PROSPECTIVE_STORAGE: u64 = 952;
pub const WIDE_951_FUEL: u64 = 8;
pub const WIDE_951_EXPRESSION_DEPTH: u32 = 2;
pub const WIDE_951_BINARY_PARENT_EVENTS: u32 = 7;
pub const WIDE_952_TRAPPING_BINARY_EVENTS: u32 = 14;

/// FA3's `short` relationships describe the original written/MIR operands.
/// The failed-fuel neighbor has selected and reached the left literal even
/// though that literal neither charges fuel successfully nor completes.
/// These are independent expectations, never fabricated carrier records.
pub const SHORT_AND_ARITY: u16 = 2;
pub const SHORT_LEFT_ORDINAL: u16 = 0;
pub const SHORT_SKIPPED_RIGHT_ORDINAL: u16 = 1;
pub const SHORT_FUEL_THREE_REACHED: u32 = 4;

/// The two frozen publication neighbors include parent-owned history, not
/// just a final outcome. These are expectations for independently validated
/// evidence; the total is not permission to manufacture records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidePublicationNeighbor {
    pub limit: u64,
    pub storage_before: u64,
    pub requested: u64,
    pub literal_publishes: bool,
    pub parent_suspended_at_terminal: bool,
    pub parent_completes: bool,
    pub parent_prefix_records: u32,
    pub trapping_parent_records: Option<u32>,
    pub primary: Outcome,
}

pub const WIDE_PUBLICATION_NEIGHBORS: [WidePublicationNeighbor; 2] = [
    WidePublicationNeighbor {
        limit: 951,
        storage_before: 904,
        requested: 952,
        literal_publishes: false,
        parent_suspended_at_terminal: true,
        parent_completes: false,
        parent_prefix_records: 7,
        trapping_parent_records: None,
        primary: Outcome::WorkingStorageLimit,
    },
    WidePublicationNeighbor {
        limit: 952,
        storage_before: 904,
        requested: 952,
        literal_publishes: true,
        parent_suspended_at_terminal: false,
        parent_completes: false,
        parent_prefix_records: 7,
        trapping_parent_records: Some(14),
        primary: Outcome::RangeTrap(-9_223_372_036_854_775_809_i128),
    },
];

/// Independent FA2-R1 scalar expectations. These constants are comparison
/// inputs only: generated code and evidence adapters must retain actual state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScalarEncoding {
    pub kind: u16,
    pub nominal: u32,
    pub payload0: u64,
    pub payload1: u64,
    pub mask: u16,
}

pub const RAW_NEGATIVE_THREE: ScalarEncoding = ScalarEncoding {
    kind: 2,
    nominal: 0xffff_fffd,
    payload0: 0xffff_ffff_ffff_fffd,
    payload1: 0,
    mask: 0,
};
pub const RAW_ONE: ScalarEncoding = ScalarEncoding {
    kind: 2,
    nominal: 0xffff_fffd,
    payload0: 1,
    payload1: 0,
    mask: 0,
};
pub const WORD_TRAP_1002: ScalarEncoding = ScalarEncoding {
    kind: 4,
    nominal: 0,
    payload0: 1002,
    payload1: 0,
    mask: 0,
};
pub const WIDE_TRAP_MIN_MINUS_ONE: ScalarEncoding = ScalarEncoding {
    kind: 4,
    nominal: 2,
    payload0: 0x7fff_ffff_ffff_ffff,
    payload1: 0xffff_ffff_ffff_ffff,
    mask: 0,
};

/// Fixed source coordinates for the admitted block origins. Function-boundary
/// origins use the original function declaration spans, not these entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Origin {
    pub function: u32,
    pub block: u32,
    pub kind: &'static str,
    pub line: u32,
    pub column: u32,
    pub byte_start: u32,
    pub byte_end: u32,
}

/// Function-boundary spans from the independently inspected frozen fixture.
/// Byte end is exclusive, including the closing function brace. These are
/// static source expectations, never substituted for an observed origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunctionOrigin {
    pub function: u32,
    pub line: u32,
    pub column: u32,
    pub byte_start: u32,
    pub byte_end: u32,
}

pub const FUNCTION_ORIGINS: [FunctionOrigin; 7] = [
    FunctionOrigin {
        function: 0,
        line: 7,
        column: 1,
        byte_start: 226,
        byte_end: 292,
    },
    FunctionOrigin {
        function: 1,
        line: 10,
        column: 1,
        byte_start: 293,
        byte_end: 354,
    },
    FunctionOrigin {
        function: 2,
        line: 13,
        column: 1,
        byte_start: 355,
        byte_end: 652,
    },
    FunctionOrigin {
        function: 3,
        line: 26,
        column: 1,
        byte_start: 653,
        byte_end: 752,
    },
    FunctionOrigin {
        function: 4,
        line: 31,
        column: 1,
        byte_start: 753,
        byte_end: 819,
    },
    FunctionOrigin {
        function: 5,
        line: 34,
        column: 1,
        byte_start: 820,
        byte_end: 885,
    },
    FunctionOrigin {
        function: 6,
        line: 37,
        column: 1,
        byte_start: 886,
        byte_end: 946,
    },
];

pub const ORIGINS: [Origin; 13] = [
    Origin {
        function: 0,
        block: 0,
        kind: "Statement",
        line: 8,
        column: 5,
        byte_start: 257,
        byte_end: 290,
    },
    Origin {
        function: 1,
        block: 0,
        kind: "Statement",
        line: 11,
        column: 5,
        byte_start: 334,
        byte_end: 352,
    },
    Origin {
        function: 2,
        block: 0,
        kind: "While",
        line: 15,
        column: 5,
        byte_start: 421,
        byte_end: 632,
    },
    Origin {
        function: 2,
        block: 1,
        kind: "While",
        line: 15,
        column: 5,
        byte_start: 421,
        byte_end: 632,
    },
    Origin {
        function: 2,
        block: 2,
        kind: "If",
        line: 17,
        column: 9,
        byte_start: 487,
        byte_end: 589,
    },
    Origin {
        function: 2,
        block: 3,
        kind: "Statement",
        line: 24,
        column: 5,
        byte_start: 637,
        byte_end: 650,
    },
    Origin {
        function: 2,
        block: 4,
        kind: "If",
        line: 17,
        column: 9,
        byte_start: 487,
        byte_end: 589,
    },
    Origin {
        function: 2,
        block: 5,
        kind: "If",
        line: 17,
        column: 9,
        byte_start: 487,
        byte_end: 589,
    },
    Origin {
        function: 2,
        block: 6,
        kind: "While",
        line: 15,
        column: 5,
        byte_start: 421,
        byte_end: 632,
    },
    Origin {
        function: 3,
        block: 0,
        kind: "Statement",
        line: 29,
        column: 5,
        byte_start: 733,
        byte_end: 750,
    },
    Origin {
        function: 4,
        block: 0,
        kind: "Statement",
        line: 32,
        column: 5,
        byte_start: 784,
        byte_end: 817,
    },
    Origin {
        function: 5,
        block: 0,
        kind: "Statement",
        line: 35,
        column: 5,
        byte_start: 855,
        byte_end: 883,
    },
    Origin {
        function: 6,
        block: 0,
        kind: "Statement",
        line: 38,
        column: 5,
        byte_start: 921,
        byte_end: 944,
    },
];

/// Nonuniform event-bound components, in the order specified by EV2. These
/// are ceiling contributions rather than exact counts to be manufactured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventBound {
    pub root: &'static str,
    pub cuts: u32,
    pub reached: u32,
    pub completed: u32,
    pub suspensions: u32,
    pub activations: u32,
    pub branch_delivery_terminal: u32,
    pub slot_lifecycle: u32,
    pub field_mutations: u32,
    pub sum: u32,
}

pub const EVENT_BOUNDS: [EventBound; 4] = [
    EventBound {
        root: "compute",
        cuts: 4_258,
        reached: 1_675,
        completed: 1_675,
        suspensions: 1_157,
        activations: 132,
        branch_delivery_terminal: 131,
        slot_lifecycle: 6_110,
        field_mutations: 128,
        sum: 15_266,
    },
    EventBound {
        root: "trap",
        cuts: 52,
        reached: 18,
        completed: 14,
        suspensions: 12,
        activations: 6,
        branch_delivery_terminal: 2,
        slot_lifecycle: 55,
        field_mutations: 1,
        sum: 160,
    },
    EventBound {
        root: "short",
        cuts: 14,
        reached: 4,
        completed: 4,
        suspensions: 2,
        activations: 2,
        branch_delivery_terminal: 3,
        slot_lifecycle: 15,
        field_mutations: 0,
        sum: 44,
    },
    EventBound {
        root: "wide_trap",
        cuts: 24,
        reached: 8,
        completed: 6,
        suspensions: 5,
        activations: 4,
        branch_delivery_terminal: 2,
        slot_lifecycle: 20,
        field_mutations: 0,
        sum: 69,
    },
];

/// The static count is derived from the approved closure; the occurrence
/// counts are independent expectations for the selected nominal execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OperationCensus {
    pub root: &'static str,
    pub static_entries: u32,
    pub static_statements: u32,
    pub static_terminators: u32,
    pub static_expressions: u32,
    pub dynamic_entries: u32,
    pub dynamic_statements: u32,
    pub dynamic_terminators: u32,
    pub dynamic_expressions: u32,
    pub storage_cuts: u32,
    pub task_growth_cuts: u32,
}

pub const OPERATION_CENSUS: [OperationCensus; 4] = [
    OperationCensus {
        root: "compute",
        static_entries: 3,
        static_statements: 5,
        static_terminators: 9,
        static_expressions: 23,
        dynamic_entries: 66,
        dynamic_statements: 193,
        dynamic_terminators: 324,
        dynamic_expressions: 1_092,
        storage_cuts: 1_425,
        task_growth_cuts: 6,
    },
    OperationCensus {
        root: "trap",
        static_entries: 3,
        static_statements: 2,
        static_terminators: 3,
        static_expressions: 10,
        dynamic_entries: 3,
        dynamic_statements: 2,
        dynamic_terminators: 3,
        dynamic_expressions: 10,
        storage_cuts: 21,
        task_growth_cuts: 6,
    },
    OperationCensus {
        root: "short",
        static_entries: 2,
        static_statements: 0,
        static_terminators: 2,
        static_expressions: 9,
        dynamic_entries: 1,
        dynamic_statements: 0,
        dynamic_terminators: 1,
        dynamic_expressions: 2,
        storage_cuts: 7,
        task_growth_cuts: 3,
    },
    OperationCensus {
        root: "wide_trap",
        static_entries: 2,
        static_statements: 0,
        static_terminators: 2,
        static_expressions: 4,
        dynamic_entries: 2,
        dynamic_statements: 0,
        dynamic_terminators: 2,
        dynamic_expressions: 4,
        storage_cuts: 10,
        task_growth_cuts: 5,
    },
];

/// Expected generation census; accepting a matching total alone cannot prove
/// slot ownership or the ordered lifecycle transitions required by EV2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generations {
    pub root: &'static str,
    pub expression_outputs: u32,
    pub parameters: u32,
    pub locals: u32,
    pub trap_operands: u32,
    pub root_delivery: u32,
    pub total: u32,
}

pub const GENERATIONS: [Generations; 4] = [
    Generations {
        root: "compute",
        expression_outputs: 1_092,
        parameters: 64,
        locals: 65,
        trap_operands: 0,
        root_delivery: 1,
        total: 1_222,
    },
    Generations {
        root: "trap",
        expression_outputs: 8,
        parameters: 1,
        locals: 1,
        trap_operands: 1,
        root_delivery: 0,
        total: 11,
    },
    Generations {
        root: "short",
        expression_outputs: 2,
        parameters: 0,
        locals: 0,
        trap_operands: 0,
        root_delivery: 1,
        total: 3,
    },
    Generations {
        root: "wide_trap",
        expression_outputs: 3,
        parameters: 0,
        locals: 0,
        trap_operands: 1,
        root_delivery: 0,
        total: 4,
    },
];

/// Compute storage-cut decomposition, preserving site ownership.
pub const COMPUTE_STORAGE_CUTS: [(&str, u32); 8] = [
    ("entries", 67),
    ("let", 132),
    ("field_assignments", 128),
    ("successful_returns", 67),
    ("record_construction", 4),
    ("eager_binaries", 319),
    ("ordinary_value_expressions", 707),
    ("record_local_move_lookup", 1),
];
