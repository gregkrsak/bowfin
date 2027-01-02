use crate::lexer::Span;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Program {
    pub ranges: Vec<RangeType>,
    pub records: Vec<RecordDef>,
    pub functions: Vec<FunctionDecl>,
    pub statements: Vec<Statement>,
}

/// Executable prototype statements retain source order, including construction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Statement {
    Binding(RecordBinding),
    Call(Call),
}

// Parsed nominal signed 64-bit integer range declaration, optionally refined
// from an existing parent range declaration via an explicit of-parent clause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RangeType {
    pub name: String,
    pub min: i64,
    pub max: i64,
    pub parent: Option<(String, Span)>,
    pub span: Span,
}

// Parsed nominal record declaration. When is_linear is true, the record was
// declared with the linear record header and carries must-consume ownership
// obligations rather than default affine Move semantics.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordDef {
    pub name: String,
    pub is_linear: bool,
    pub fields: Vec<RecordFieldDecl>,
    pub span: Span,
}

/// Source declarations remain ordered and individually spanned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordFieldDecl {
    pub name: String,
    pub ty: String,
    pub span: Span,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordFieldInit {
    pub name: String,
    pub value: Expr,
    pub span: Span,
}

// Parsed field binding inside an explicit record destructuring let statement,
// supporting both field: binding and shorthand field forms with optional mutability.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordFieldBinding {
    pub field: String,
    pub binding: String,
    pub mutable: bool,
    pub field_span: Span,
    pub binding_span: Span,
}

/// Both function forms share source declaration order and a name namespace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FunctionDecl {
    Ordinary(ValueFunction),
    Verified(VerifiedFunction),
}
impl FunctionDecl {
    pub fn name(&self) -> &str {
        match self {
            Self::Ordinary(f) => &f.name,
            Self::Verified(f) => &f.name,
        }
    }
    pub fn span(&self) -> Span {
        match self {
            Self::Ordinary(f) => f.span,
            Self::Verified(f) => f.span,
        }
    }
    pub fn as_verified(&self) -> Option<&VerifiedFunction> {
        match self {
            Self::Verified(f) => Some(f),
            Self::Ordinary(_) => None,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueFunction {
    pub name: String,
    pub parameters: Vec<ValueParameter>,
    /// None is explicitly NoValue; Some(T) is Value(T), never result inference.
    pub return_type: Option<ValueType>,
    pub effects: Option<EffectClause>,
    pub body: Vec<ValueStatement>,
    pub span: Span,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectClause {
    pub span: Span,
    pub names: Vec<EffectName>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectName {
    pub name: String,
    pub span: Span,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueParameter {
    pub name: String,
    pub ty: ValueType,
    pub span: Span,
}
/// Flat source reference prefixes preserve even unsupported nested signatures,
/// and span records the exact source coordinates of the type annotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueType {
    pub name: String,
    pub references: Vec<BorrowKind>,
    /// Flat postorder syntax avoids recursive type allocation and destruction.
    /// Empty for predecessor named types; the last node is the Result root.
    pub result_nodes: Vec<ResultTypeSyntax>,
    /// Full source span of this type annotation from any leading '&' through
    /// its closing identifier or '>' delimiter.
    pub span: Span,
}
/// Individual postorder node inside a Result<success: ..., failure: ...> type
/// annotation, retaining the exact source span of each payload or nested Result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResultTypeSyntax {
    Owned {
        name: String,
        span: Span,
    },
    Result {
        success: usize,
        failure: usize,
        span: Span,
    },
}

/// The two semantic variants. Both accepted failure spellings normalize here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ResultTag {
    Ok,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchArm {
    pub tag: ResultTag,
    pub binding: String,
    pub pattern_span: Span,
    pub body: Vec<ValueStatement>,
    pub span: Span,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorrowKind {
    Shared,
    Mutable,
}
/// Exact contextual phrase and success binding origins; no runtime name lookup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropagationSyntax {
    pub phrase: Span,
    pub binding: Span,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueStatement {
    Match {
        scrutinee: Expr,
        arms: Vec<MatchArm>,
        span: Span,
    },
    ReturnNoValue {
        span: Span,
    },
    CallNoValue {
        callee: String,
        arguments: Vec<Expr>,
        span: Span,
    },
    // Liveness-scoped error compensation statement that arms an infallible
    // no-value consuming call to execute only on subsequent or return error
    // propagation edges while its target linear binding remains live.
    OnError {
        callee: String,
        arguments: Vec<Expr>,
        span: Span,
    },
    Break {
        span: Span,
    },
    Continue {
        span: Span,
    },
    While {
        condition: Expr,
        body: Vec<ValueStatement>,
        span: Span,
    },
    FieldAssign {
        owner: String,
        field: String,
        owner_span: Span,
        field_span: Span,
        value: Expr,
        span: Span,
    },
    Assign {
        target: String,
        value: Expr,
        span: Span,
    },
    If {
        condition: Expr,
        then_body: Vec<ValueStatement>,
        else_body: Option<Vec<ValueStatement>>,
        span: Span,
    },
    DerefAssign {
        reference: String,
        value: Expr,
        span: Span,
    },
    Let {
        name: String,
        mutable: bool,
        initializer: Expr,
        propagation: Option<PropagationSyntax>,
        span: Span,
    },
    // Explicit record destructuring statement consuming an owned record or
    // linear record value and binding every declared field by name.
    RecordDestructure {
        record: String,
        record_span: Span,
        fields: Vec<RecordFieldBinding>,
        initializer: Expr,
        span: Span,
    },
    Return {
        value: Expr,
        span: Span,
    },
}

impl ValueStatement {
    // Narrow structural fallthrough only: a while always retains its false exit.
    pub(crate) fn falls_through(&self) -> bool {
        match self {
            Self::Match { arms, .. } => arms
                .iter()
                .any(|a| a.body.last().map_or(true, Self::falls_through)),
            Self::Continue { .. }
            | Self::Break { .. }
            | Self::Return { .. }
            | Self::ReturnNoValue { .. } => false,
            Self::If {
                then_body,
                else_body,
                ..
            } => {
                then_body.last().map_or(true, Self::falls_through)
                    || else_body
                        .as_ref()
                        .and_then(|b| b.last())
                        .map_or(true, Self::falls_through)
            }
            _ => true,
        }
    }
}

// Straight-line verified function declaration carrying unresolved source
// contracts, exact parameter and type token spans, and zero or more compound
// state-field assignment steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedFunction {
    pub name: String,
    pub span: Span,
    pub state_param: String,
    pub state_param_span: Span,
    pub state_type: String,
    pub state_type_span: Span,
    pub amount_param: String,
    pub amount_param_span: Span,
    pub amount_type: String,
    pub amount_type_span: Span,
    pub requires: Expr,
    pub ensures: Expr,
    pub body: Vec<VerifiedAssign>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldAccess {
    pub binding: String,
    pub field: String,
    pub field_span: Span,
    pub span: Span,
}

/// Source expression tree; identifiers are deliberately unresolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExprKind {
    ResultConstruct {
        tag: ResultTag,
        payload: Box<Expr>,
        variant_span: Span,
    },
    RecordConstruct {
        record: String,
        fields: Vec<RecordFieldInit>,
        record_span: Span,
    },
    IfValue {
        condition: Box<Expr>,
        then_value: Box<Expr>,
        else_value: Box<Expr>,
    },
    BoolLiteral(bool),
    IntegerLiteral(i64),
    Name(String),
    Deref {
        reference: String,
    },
    Borrow {
        kind: BorrowKind,
        target: String,
    },
    Call {
        callee: String,
        arguments: Vec<Expr>,
    },
    FieldAccess(FieldAccess),
    OldField(FieldAccess),
    Unary {
        op: UnaryOp,
        operand: Box<Expr>,
    },
    Binary {
        op: BinaryOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Not,
}
// Supported infix binary operators across ordinary expressions and contracts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Subtract,
    LessEqual,
    Equal,
    And,
    Or,
}
impl BinaryOp {
    // Return the canonical source token spelling for diagnostics and formatting.
    pub fn spelling(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Subtract => "-",
            Self::LessEqual => "<=",
            Self::Equal => "==",
            Self::And => "&&",
            Self::Or => "||",
        }
    }
}

// Compound arithmetic assignment operator permitted on the mutable state field
// inside a verified function body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifiedAssignOp {
    Add,
    Subtract,
}

impl VerifiedAssignOp {
    // Return the operator role phrase used by type-checking and verifier diagnostics.
    pub fn diagnostic_name(self) -> &'static str {
        match self {
            Self::Add => "add-assignment",
            Self::Subtract => "subtract-assignment",
        }
    }
}

// Single straight-line compound state-field mutation statement in a verified body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedAssign {
    pub op: VerifiedAssignOp,
    pub target: FieldAccess,
    pub operand: Expr,
    pub span: Span,
}

// Retain the historical type alias so any external AST consumers continue compiling.
pub type Subtract = VerifiedAssign;

// Single named integer-literal field initializer in a top-level harness record binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessFieldInit {
    pub name: String,
    pub value: i64,
    pub span: Span,
}

// Top-level verification harness record binding initializing one or more named-range fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordBinding {
    pub name: String,
    pub mutable: bool,
    pub record_type: String,
    pub fields: Vec<HarnessFieldInit>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub function: String,
    pub binding: String,
    pub amount: i64,
    pub span: Span,
}
