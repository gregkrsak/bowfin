use std::cell::Cell;
use std::fmt;

use crate::ast::{
    BinaryOp, Call, Expr, ExprKind, FieldAccess, FunctionDecl, HarnessFieldInit, Program,
    RangeType, RecordBinding, RecordDef, Statement, UnaryOp, ValueFunction, ValueParameter,
    ValueStatement, VerifiedAssign, VerifiedAssignOp, VerifiedFunction,
};
use crate::lexer::{Span, Token, TokenKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub span: Span,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at {}:{}",
            self.message, self.span.line, self.span.column
        )
    }
}

impl std::error::Error for ParseError {}

// Conservative fail-closed combined block-recursion and expression-nesting
// ceiling enforced when no bounded::Context is supplied (parse_source and
// compile_source, backing bowfin check and bowfin verify). Set to 64 (double
// AdmissionLimits::MAX at 32) so every accepted program completes downstream
// type checking, ownership analysis, MIR lowering, and verification with
// generous stack headroom on standard 2 MiB dev-profile Rust worker threads.
// Bounded execution paths (prepare_execution) continue to enforce their
// stricter configured AdmissionLimits::traversal_depth (24 default, 32 max)
// unchanged.
const UNBOUNDED_PARSER_DEPTH_CAP: usize = 64;

// RAII recursion depth guard covering recursive parser entry points. When an
// explicit bounded::Context is active, this delegates directly to
// Context::enter so existing bounded-admission error reporting and budgets stay
// identical; otherwise it increments and decrements a per-parse Cell<usize>
// counter capped at UNBOUNDED_PARSER_DEPTH_CAP.
enum ParserDepthGuard<'a> {
    Bounded(crate::bounded::Depth<'a>),
    Fallback(&'a Cell<usize>),
}

impl Drop for ParserDepthGuard<'_> {
    fn drop(&mut self) {
        match self {
            Self::Bounded(_guard) => {}
            Self::Fallback(counter) => counter.set(counter.get() - 1),
        }
    }
}

pub fn parse(tokens: &[Token]) -> Result<Program, ParseError> {
    let fallback_depth = Cell::new(0);
    Parser {
        tokens,
        current: 0,
        context: None,
        fallback_depth: Some(&fallback_depth),
    }
    .parse_program()
}

pub(crate) fn parse_bounded<'a>(
    tokens: &'a [Token],
    context: &'a crate::bounded::Context,
) -> Result<Program, ParseError> {
    Parser {
        tokens,
        current: 0,
        context: Some(context),
        fallback_depth: None,
    }
    .parse_program()
}

struct Parser<'a> {
    tokens: &'a [Token],
    current: usize,
    context: Option<&'a crate::bounded::Context>,
    fallback_depth: Option<&'a Cell<usize>>,
}

impl<'a> Parser<'a> {
    // Enter one recursive parser frame, delegating to bounded::Context::enter
    // when active and otherwise enforcing UNBOUNDED_PARSER_DEPTH_CAP so
    // unbounded check and verify calls fail closed with a clean diagnostic
    // instead of overflowing the Rust call stack.
    fn enter_depth(&self) -> Result<ParserDepthGuard<'a>, ParseError> {
        if let Some(context) = self.context {
            return context
                .enter(self.tokens[self.current].span)
                .map(ParserDepthGuard::Bounded)
                .map_err(|_| self.error("configured parser depth exhausted".into()));
        }
        if let Some(counter) = self.fallback_depth {
            let next = counter.get().saturating_add(1);
            if next > UNBOUNDED_PARSER_DEPTH_CAP {
                return Err(self.error(format!(
                    "parser recursion depth exceeds maximum supported nesting limit ({UNBOUNDED_PARSER_DEPTH_CAP})"
                )));
            }
            counter.set(next);
            return Ok(ParserDepthGuard::Fallback(counter));
        }
        unreachable!("Parser constructs either a bounded context or a fallback depth counter")
    }

    // Validate constructed AST expression height, preserving bounded::Context
    // limits verbatim when active and otherwise seeding visit_unbounded from
    // the active enclosing fallback_depth so enclosing if, while, match, and
    // initializer blocks share one combined UNBOUNDED_PARSER_DEPTH_CAP budget
    // with iterative binary operator spines and composite expressions.
    fn check_expression_depth(&self, expression: &Expr) -> Result<(), ParseError> {
        if let Some(context) = self.context {
            return context
                .expression(expression)
                .map_err(|_| self.error("configured expression depth exhausted".into()));
        }
        fn visit_unbounded(expr: &Expr, depth: usize) -> Result<(), Span> {
            if depth > UNBOUNDED_PARSER_DEPTH_CAP {
                return Err(expr.span);
            }
            match &expr.kind {
                ExprKind::Binary { left, right, .. } => {
                    visit_unbounded(left, depth + 1)?;
                    visit_unbounded(right, depth + 1)?;
                }
                ExprKind::Unary { operand, .. } => visit_unbounded(operand, depth + 1)?,
                ExprKind::ResultConstruct { payload, .. } => visit_unbounded(payload, depth + 1)?,
                ExprKind::Call { arguments, .. } => {
                    for arg in arguments {
                        visit_unbounded(arg, depth + 1)?;
                    }
                }
                ExprKind::RecordConstruct { fields, .. } => {
                    for field in fields {
                        visit_unbounded(&field.value, depth + 1)?;
                    }
                }
                ExprKind::IfValue {
                    condition,
                    then_value,
                    else_value,
                } => {
                    visit_unbounded(condition, depth + 1)?;
                    visit_unbounded(then_value, depth + 1)?;
                    visit_unbounded(else_value, depth + 1)?;
                }
                _ => {}
            }
            Ok(())
        }
        let initial_depth = self
            .fallback_depth
            .map_or(1, |counter| counter.get().max(1));
        visit_unbounded(expression, initial_depth).map_err(|_| {
            self.error(format!(
                "expression nesting depth exceeds maximum supported limit ({UNBOUNDED_PARSER_DEPTH_CAP})"
            ))
        })
    }
    fn parse_program(&mut self) -> Result<Program, ParseError> {
        let mut program = Program::default();

        while !self.at(&TokenKind::Eof) {
            if self.at(&TokenKind::Type) {
                program.ranges.push(self.parse_range_type()?);
            } else if self.at(&TokenKind::Linear) {
                // Accept the opt-in linear qualifier strictly before a record
                // declaration header and diagnose misplaced top-level uses in
                // plain English at the linear token span.
                let linear_span = self.advance().span;
                if !self.at(&TokenKind::Record) {
                    return Err(ParseError {
                        message: "linear qualifier is supported only on record declarations; write linear record Name { ... }".into(),
                        span: linear_span,
                    });
                }
                program
                    .records
                    .push(self.parse_record(true, Some(linear_span))?);
            } else if self.at(&TokenKind::Record) {
                program.records.push(self.parse_record(false, None)?);
            } else if self.at(&TokenKind::Verified) {
                program
                    .functions
                    .push(FunctionDecl::Verified(self.parse_verified_function()?));
            } else if self.at(&TokenKind::Fn) {
                program
                    .functions
                    .push(FunctionDecl::Ordinary(self.parse_value_function()?));
            } else if self.at(&TokenKind::Let) {
                program
                    .statements
                    .push(Statement::Binding(self.parse_binding()?));
            } else if matches!(self.peek_kind(), TokenKind::Ident(_))
                && self.lookahead_is(1, &TokenKind::LParen)
            {
                program.statements.push(Statement::Call(self.parse_call()?));
            } else {
                return Err(self.error(format!(
                    "unsupported or unexpected top-level token in prototype: {}",
                    self.peek_kind().describe()
                )));
            }
        }

        Ok(program)
    }

    // Parse a nominal range declaration and an optional contextual of-parent
    // subrange clause without reserving the word of outside range headers.
    fn parse_range_type(&mut self) -> Result<RangeType, ParseError> {
        let span = self.expect(&TokenKind::Type)?.span;
        let name = self.expect_ident()?;
        self.expect(&TokenKind::Equal)?;
        self.expect(&TokenKind::Range)?;
        let min = self.expect_number()?;
        self.expect(&TokenKind::DotDot)?;
        let max = self.expect_number()?;
        let parent = if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "of") {
            self.advance();
            let parent_span = self.tokens[self.current].span;
            let parent_name = if self.at(&TokenKind::Bool) {
                self.advance();
                "bool".into()
            } else if self.at(&TokenKind::Result) {
                self.advance();
                "Result".into()
            } else {
                self.expect_ident()?
            };
            Some((parent_name, parent_span))
        } else {
            None
        };
        self.expect(&TokenKind::Semicolon)?;

        Ok(RangeType {
            name,
            min,
            max,
            parent,
            span,
        })
    }

    // Parse either an affine Move record declaration or an opt-in must-consume
    // linear record declaration, anchoring the declaration span at the leading
    // linear keyword when present.
    fn parse_record(
        &mut self,
        is_linear: bool,
        leading_span: Option<Span>,
    ) -> Result<RecordDef, ParseError> {
        let record_span = self.expect(&TokenKind::Record)?.span;
        let span = leading_span.unwrap_or(record_span);
        let name = self.expect_ident()?;
        self.expect(&TokenKind::LBrace)?;
        if self.at(&TokenKind::RBrace) {
            return Err(
                self.error("record declaration requires at least one named-range field".into())
            );
        }
        let mut fields = Vec::new();
        loop {
            let start = self.tokens[self.current].span;
            if !matches!(self.peek_kind(), TokenKind::Ident(_)) {
                return Err(self.error("record declaration requires a field name".into()));
            }
            let field_name = self.expect_ident()?;
            if !self.at(&TokenKind::Colon) {
                return Err(
                    self.error("record declaration requires ':' after the field name".into())
                );
            }
            self.advance();
            // Diagnose built-in non-range keyword types (bool and Result)
            // explicitly in record field position rather than emitting generic
            // identifier or reserved-keyword syntax messages (Issue #295).
            let record_kind = if is_linear { "linear record" } else { "record" };
            if self.at(&TokenKind::Bool) {
                return Err(self.error(format!(
                    "{record_kind} {name} field {field_name} cannot have non-range type bool"
                )));
            }
            if self.at(&TokenKind::Result) {
                return Err(self.error(format!(
                    "{record_kind} {name} field {field_name} cannot have non-range type Result"
                )));
            }
            let ty = self.expect_ident()?;
            fields.push(crate::ast::RecordFieldDecl {
                name: field_name,
                ty,
                span: Span {
                    end: self.tokens[self.current - 1].span.end,
                    ..start
                },
            });
            if self.at(&TokenKind::RBrace) {
                break;
            }
            if !self.at(&TokenKind::Comma) {
                return Err(self.error(
                    "record declaration requires ',' between fields and a closing brace".into(),
                ));
            }
            self.advance();
            if self.at(&TokenKind::RBrace) {
                break;
            }
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(RecordDef {
            name,
            is_linear,
            fields,
            span,
        })
    }

    fn parse_verified_function(&mut self) -> Result<VerifiedFunction, ParseError> {
        let span = self.expect(&TokenKind::Verified)?.span;
        self.expect(&TokenKind::Fn)?;
        let name = self.expect_ident()?;
        self.expect(&TokenKind::LParen)?;

        let state_param_span = self.peek().span;
        let state_param = self.expect_ident()?;
        self.expect(&TokenKind::Colon)?;
        self.expect(&TokenKind::Amp)?;
        self.expect(&TokenKind::Mut)?;
        let state_type_span = self.peek().span;
        let state_type = self.expect_ident()?;
        self.expect(&TokenKind::Comma)?;

        let amount_param_span = self.peek().span;
        let amount_param = self.expect_ident()?;
        self.expect(&TokenKind::Colon)?;
        let amount_type_span = self.peek().span;
        let amount_type = self.expect_ident()?;
        self.expect(&TokenKind::RParen)?;

        self.expect(&TokenKind::Requires)?;
        let requires = self.parse_expression(0)?;
        self.expect(&TokenKind::Ensures)?;
        let ensures = self.parse_condition()?;

        self.expect(&TokenKind::LBrace)?;
        let mut body = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            if self.at(&TokenKind::Eof) {
                return Err(self.error(
                    "unclosed '{' in verified function body; expected '}' before end of file"
                        .into(),
                ));
            }
            let target = self.parse_field_access()?;
            let statement_span = target.span;
            // Verified bodies accept first-class compound addition and compound
            // subtraction assignments on the mutable state field while preserving
            // the target field span for counterexample and type diagnostics.
            let op = if self.at(&TokenKind::PlusEqual) {
                self.advance();
                VerifiedAssignOp::Add
            } else if self.at(&TokenKind::MinusEqual) {
                self.advance();
                VerifiedAssignOp::Subtract
            } else {
                return Err(self.error(format!(
                    "unsupported or malformed prototype syntax: expected '+=' or '-=', found {}",
                    self.peek_kind().describe()
                )));
            };
            let operand = self.parse_expression(0)?;
            self.expect(&TokenKind::Semicolon)?;
            body.push(VerifiedAssign {
                op,
                target,
                operand,
                span: statement_span,
            });
        }
        self.expect(&TokenKind::RBrace)?;

        Ok(VerifiedFunction {
            name,
            span,
            state_param,
            state_param_span,
            state_type,
            state_type_span,
            amount_param,
            amount_param_span,
            amount_type,
            amount_type_span,
            requires,
            ensures,
            body,
        })
    }

    fn parse_value_type(&mut self) -> Result<crate::ast::ValueType, ParseError> {
        let start = self.peek().span;
        let mut references = Vec::new();
        while self.at(&TokenKind::Amp) || self.at(&TokenKind::AndAnd) {
            if self.at(&TokenKind::AndAnd) {
                references.push(crate::ast::BorrowKind::Shared);
            }
            self.advance();
            let kind = if self.at(&TokenKind::Mut) {
                self.advance();
                crate::ast::BorrowKind::Mutable
            } else {
                crate::ast::BorrowKind::Shared
            };
            references.push(kind);
        }
        let mut result_nodes = Vec::new();
        let name = if self.at(&TokenKind::Result) {
            self.parse_result_type_node(&mut result_nodes, 0)?;
            "Result".into()
        } else if self.at(&TokenKind::Bool) {
            self.advance();
            "bool".into()
        } else {
            self.expect_ident()?
        };
        let end = self.tokens[self.current - 1].span.end;
        Ok(crate::ast::ValueType {
            name,
            references,
            result_nodes,
            span: Span { end, ..start },
        })
    }
    fn parse_result_type_node(
        &mut self,
        nodes: &mut Vec<crate::ast::ResultTypeSyntax>,
        depth: usize,
    ) -> Result<usize, ParseError> {
        let _depth = if self.context.is_none() {
            Some(self.enter_depth()?)
        } else {
            None
        };
        let limit = self.context.map_or(32, |c| c.limits.traversal_depth);
        if depth >= limit {
            return Err(
                self.result_resource_error(crate::bounded::ResourceFailure::limit(
                    "Result syntax depth",
                    self.peek().span,
                )),
            );
        }
        if nodes.len() >= 4096 {
            return Err(
                self.result_resource_error(crate::bounded::ResourceFailure::limit(
                    "Result syntax nodes",
                    self.peek().span,
                )),
            );
        }
        let node_start = self.peek().span;
        let node = if self.at(&TokenKind::Result) {
            self.advance();
            self.expect(&TokenKind::Less)?;
            if self.expect_ident()? != "success" {
                return Err(self.error(
                    "Result requires success: followed by failure: exactly once in that order"
                        .into(),
                ));
            }
            self.expect(&TokenKind::Colon)?;
            let success = self.parse_result_type_node(nodes, depth + 1)?;
            self.expect(&TokenKind::Comma)?;
            if self.expect_ident()? != "failure" {
                return Err(self.error("Result requires failure: after its success payload".into()));
            }
            self.expect(&TokenKind::Colon)?;
            let failure = self.parse_result_type_node(nodes, depth + 1)?;
            let end = self.expect(&TokenKind::Greater)?.span.end;
            crate::ast::ResultTypeSyntax::Result {
                success,
                failure,
                span: Span { end, ..node_start },
            }
        } else if self.at(&TokenKind::Bool) {
            let span = self.advance().span;
            crate::ast::ResultTypeSyntax::Owned {
                name: "bool".into(),
                span,
            }
        } else {
            let span = self.peek().span;
            let name = self.expect_ident()?;
            crate::ast::ResultTypeSyntax::Owned { name, span }
        };
        // A parent may finish after its children fill the flat node budget.
        if nodes.len() >= 4096 {
            return Err(
                self.result_resource_error(crate::bounded::ResourceFailure::limit(
                    "Result syntax nodes",
                    self.peek().span,
                )),
            );
        }
        crate::bounded::result_admission::reserve(
            nodes,
            1,
            crate::bounded::result_admission::Allocation::Syntax,
            self.peek().span,
        )
        .map_err(|failure| self.result_resource_error(failure))?;
        let id = nodes.len();
        nodes.push(node);
        Ok(id)
    }
    fn parse_value_function(&mut self) -> Result<ValueFunction, ParseError> {
        let start = self.expect(&TokenKind::Fn)?.span;
        let name = self.expect_ident()?;
        self.expect(&TokenKind::LParen)?;
        let mut parameters = Vec::new();
        if !self.at(&TokenKind::RParen) {
            loop {
                let span = self.tokens[self.current].span;
                let name = self.expect_ident()?;
                self.expect(&TokenKind::Colon)?;
                let ty = self.parse_value_type()?;
                let span = Span {
                    end: self.tokens[self.current - 1].span.end,
                    ..span
                };
                parameters.push(ValueParameter { name, ty, span });
                if !self.at(&TokenKind::Comma) {
                    break;
                }
                self.advance();
            }
        }
        self.expect(&TokenKind::RParen)?;
        let return_type = if self.at(&TokenKind::Arrow) {
            self.advance();
            Some(self.parse_value_type()?)
        } else {
            None
        };
        let effects = if matches!(self.peek_kind(), TokenKind::Ident(name) if name == "effects") {
            let span = self.peek().span;
            self.advance();
            let mut names = Vec::new();
            loop {
                if names.len() == 8 {
                    return Err(self
                        .error("an effects clause has at most eight distinct identities".into()));
                }
                let span = self.peek().span;
                let name = self.expect_ident()?;
                names.push(crate::ast::EffectName { name, span });
                if !self.at(&TokenKind::Comma) {
                    break;
                }
                self.advance();
            }
            let end = names.last().expect("nonempty effect clause").span.end;
            Some(crate::ast::EffectClause {
                span: Span { end, ..span },
                names,
            })
        } else {
            None
        };
        self.expect(&TokenKind::LBrace)?;
        let (body, end) = self.parse_value_block(0)?;
        Ok(ValueFunction {
            name,
            parameters,
            return_type,
            effects,
            body,
            span: Span { end, ..start },
        })
    }

    fn parse_value_block(
        &mut self,
        loop_depth: usize,
    ) -> Result<(Vec<ValueStatement>, usize), ParseError> {
        let _depth = self.enter_depth()?;
        let mut body = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            // Check end-of-file explicitly before statement dispatch so an
            // unclosed '{' block reports the missing '}' delimiter rather than
            // misdiagnosing a no-value function as a bare expression statement.
            if self.at(&TokenKind::Eof) {
                return Err(
                    self.error("unclosed '{' block; expected '}' before end of file".into())
                );
            }
            let span = self.tokens[self.current].span;
            if self.at(&TokenKind::Match) {
                let stmt = self.parse_match_statement(span, loop_depth)?;
                body.push(stmt);
            } else if self.at(&TokenKind::Break) {
                if loop_depth == 0 {
                    return Err(
                        self.error("break is permitted only inside an ordinary while loop".into())
                    );
                }
                self.advance();
                let end = self.expect(&TokenKind::Semicolon)?.span.end;
                body.push(ValueStatement::Break {
                    span: Span { end, ..span },
                });
            } else if self.at(&TokenKind::Continue) {
                if loop_depth == 0 {
                    return Err(self
                        .error("continue is permitted only inside an ordinary while loop".into()));
                }
                self.advance();
                let end = self.expect(&TokenKind::Semicolon)?.span.end;
                body.push(ValueStatement::Continue {
                    span: Span { end, ..span },
                });
            } else if self.at(&TokenKind::While) {
                self.advance();
                let condition = self.parse_condition()?;
                self.expect(&TokenKind::LBrace)?;
                let (loop_body, end) = self.parse_value_block(loop_depth + 1)?;
                body.push(ValueStatement::While {
                    condition,
                    body: loop_body,
                    span: Span { end, ..span },
                });
            } else if self.at(&TokenKind::If) {
                self.advance();
                let condition = self.parse_condition()?;
                self.expect(&TokenKind::LBrace)?;
                let (then_body, mut end) = self.parse_value_block(loop_depth)?;
                let else_body = if self.at(&TokenKind::Else) {
                    self.advance();
                    self.expect(&TokenKind::LBrace)?;
                    let (body, branch_end) = self.parse_value_block(loop_depth)?;
                    end = branch_end;
                    Some(body)
                } else {
                    None
                };
                body.push(ValueStatement::If {
                    condition,
                    then_body,
                    else_body,
                    span: Span { end, ..span },
                });
            } else {
                self.parse_leaf_value_statement(span, &mut body)?;
            }
            if !body.last().expect("parsed statement").falls_through()
                && !self.at(&TokenKind::RBrace)
            {
                if self.at(&TokenKind::Eof) {
                    return Err(
                        self.error("unclosed '{' block; expected '}' before end of file".into())
                    );
                }
                let message = if matches!(body.last(), Some(ValueStatement::Continue { .. })) {
                    "statements after continue are unsupported in the current lexical block"
                } else if matches!(body.last(), Some(ValueStatement::Break { .. })) {
                    "statements after break are unsupported in the current lexical block"
                } else {
                    "statements after a conditional with no fallthrough are unsupported in the current lexical block"
                };
                return Err(self.error(message.into()));
            }
        }
        let end = self.expect(&TokenKind::RBrace)?.span.end;
        Ok((body, end))
    }

    // Outline match-arm parsing into its own stack frame so deeply nested if
    // and while blocks do not allocate match temporaries in unoptimized debug
    // builds across all 64 permitted parser recursion frames.
    #[inline(never)]
    fn parse_match_statement(
        &mut self,
        span: Span,
        loop_depth: usize,
    ) -> Result<ValueStatement, ParseError> {
        self.advance();
        let scrutinee = self.parse_condition()?;
        self.expect(&TokenKind::LBrace)?;
        let mut arms: Vec<crate::ast::MatchArm> = Vec::new();
        while !self.at(&TokenKind::RBrace) {
            if self.at(&TokenKind::Eof) {
                return Err(self.error(
                    "unclosed '{' in match statement; expected '}' before end of file".into(),
                ));
            }
            let pattern_start = self.peek().span;
            let tag = self.parse_result_tag()?;
            if let Some(previous) = arms.iter().find(|arm| arm.tag == tag) {
                return Err(self.error(format!(
                    "duplicate canonical {tag:?} arm; previous arm at {}:{}; Error and Err denote one failure variant",
                    previous.pattern_span.line, previous.pattern_span.column
                )));
            }
            self.expect(&TokenKind::LParen)?;
            let binding = self.expect_ident()?;
            let pattern_end = self.expect(&TokenKind::RParen)?.span.end;
            self.expect(&TokenKind::FatArrow)?;
            self.expect(&TokenKind::LBrace)?;
            let (body, end) = self.parse_value_block(loop_depth)?;
            arms.push(crate::ast::MatchArm {
                tag,
                binding,
                pattern_span: Span {
                    end: pattern_end,
                    ..pattern_start
                },
                body,
                span: Span {
                    end,
                    ..pattern_start
                },
            });
        }
        if arms.len() != 2 {
            let missing = if arms.iter().any(|a| a.tag == crate::ast::ResultTag::Ok) {
                "failure arm (Error or Err)"
            } else {
                "Ok arm"
            };
            return Err(self.error(format!("Result match is missing its {missing}")));
        }
        let end = self.expect(&TokenKind::RBrace)?.span.end;
        Ok(ValueStatement::Match {
            scrutinee,
            arms,
            span: Span { end, ..span },
        })
    }

    // Outline non-block-recursive statement arms (let, record destructuring,
    // dereference writes, on error compensation, assignments, returns, calls,
    // and field assignments) so parse_value_block keeps a minimal stack frame
    // in unoptimized debug builds on 2 MiB worker threads.
    #[inline(never)]
    fn parse_leaf_value_statement(
        &mut self,
        span: Span,
        body: &mut Vec<ValueStatement>,
    ) -> Result<(), ParseError> {
        if self.at(&TokenKind::Let) {
            self.advance();
            let mutable = self.at(&TokenKind::Mut);
            if mutable {
                self.advance();
            }
            if matches!(self.peek_kind(), TokenKind::Ident(_))
                && self.lookahead_is(1, &TokenKind::LBrace)
            {
                // Explicit record destructuring: let RecordName { f1: x1, f2 } = expr;
                if mutable {
                    return Err(self.error(
                        "record destructuring places mutable on individual field bindings such as let RecordName { field: mutable local } = value; or let RecordName { mutable field } = value;"
                            .into(),
                    ));
                }
                let record_span = self.peek().span;
                let record = self.expect_ident()?;
                self.expect(&TokenKind::LBrace)?;
                if self.at(&TokenKind::RBrace) {
                    return Err(self.error(
                        "record destructuring requires at least one named field binding".into(),
                    ));
                }
                let mut fields = Vec::new();
                loop {
                    let entry_mut = self.at(&TokenKind::Mut);
                    if entry_mut {
                        self.advance();
                    }
                    if !matches!(self.peek_kind(), TokenKind::Ident(_)) {
                        return Err(self.error(
                            "record destructuring requires a field name inside braces".into(),
                        ));
                    }
                    let field_span = self.peek().span;
                    let field = self.expect_ident()?;
                    let (binding, binding_mut, binding_span) = if self.at(&TokenKind::Colon) {
                        if entry_mut {
                            return Err(self.error(
                                "place mutable after the colon before the bound local name: field: mutable local"
                                    .into(),
                            ));
                        }
                        self.advance();
                        let bind_mut = self.at(&TokenKind::Mut);
                        if bind_mut {
                            self.advance();
                        }
                        if !matches!(self.peek_kind(), TokenKind::Ident(_)) {
                            return Err(self.error(
                                "record destructuring requires a local binding name after ':'"
                                    .into(),
                            ));
                        }
                        let bspan = self.peek().span;
                        let bname = self.expect_ident()?;
                        (bname, bind_mut, bspan)
                    } else {
                        (field.clone(), entry_mut, field_span)
                    };
                    fields.push(crate::ast::RecordFieldBinding {
                        field,
                        binding,
                        mutable: binding_mut,
                        field_span,
                        binding_span,
                    });
                    if self.at(&TokenKind::RBrace) {
                        break;
                    }
                    if !self.at(&TokenKind::Comma) {
                        return Err(self.error(
                            "record destructuring requires ',' between field bindings and a closing brace"
                                .into(),
                        ));
                    }
                    self.advance();
                    if self.at(&TokenKind::RBrace) {
                        break;
                    }
                }
                self.expect(&TokenKind::RBrace)?;
                self.expect(&TokenKind::Equal)?;
                let initializer = self.parse_initializer()?;
                if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "or") {
                    return Err(self.error(
                        "record destructuring cannot combine directly with or return; bind the Result first with let value = call() or return; and then destructure value"
                            .into(),
                    ));
                }
                let end = self.expect(&TokenKind::Semicolon)?.span.end;
                body.push(ValueStatement::RecordDestructure {
                    record,
                    record_span,
                    fields,
                    initializer,
                    span: Span { end, ..span },
                });
            } else {
                let binding = self.peek().span;
                let name = self.expect_ident()?;
                self.expect(&TokenKind::Equal)?;
                let initializer = self.parse_initializer()?;
                let propagation = if matches!(self.peek_kind(), TokenKind::Ident(name) if name == "or")
                {
                    let phrase = self.advance().span;
                    let end = self.expect(&TokenKind::Return)?.span.end;
                    Some(crate::ast::PropagationSyntax {
                        phrase: Span { end, ..phrase },
                        binding,
                    })
                } else {
                    None
                };
                let end = self.expect(&TokenKind::Semicolon)?.span.end;
                body.push(ValueStatement::Let {
                    name,
                    mutable,
                    initializer,
                    propagation,
                    span: Span { end, ..span },
                });
            }
        } else if self.at(&TokenKind::Star) {
            let reference = self.parse_deref_target()?;
            let target_span = Span {
                end: self.tokens[self.current - 1].span.end,
                ..span
            };
            // Lower dereferenced compound addition assignment directly to an
            // explicit addition write-through so existing exclusive-reference,
            // loan-holding, and range-trapping checks apply without duplicating IR.
            let is_compound_add = if self.at(&TokenKind::PlusEqual) {
                self.advance();
                true
            } else {
                self.expect(&TokenKind::Equal)?;
                false
            };
            let rhs = self.parse_expression(0)?;
            let value = if is_compound_add {
                self.synthesize_compound_add(
                    Expr {
                        kind: ExprKind::Deref {
                            reference: reference.clone(),
                        },
                        span: target_span,
                    },
                    rhs,
                )?
            } else {
                rhs
            };
            let end = self.expect(&TokenKind::Semicolon)?.span.end;
            body.push(ValueStatement::DerefAssign {
                reference,
                value,
                span: Span { end, ..span },
            });
        } else if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "on")
            && matches!(
                self.tokens.get(self.current + 1).map(|token| &token.kind),
                Some(TokenKind::ReservedResult(_) | TokenKind::Error)
            )
        {
            // Contextual statement parsing for liveness-scoped error compensation:
            // recognize on error callee(args); only when the identifier on is
            // immediately followed by a reserved Result-family token, leaving on
            // completely unreserved as a variable, parameter, field, or function name.
            self.advance();
            if !matches!(self.peek_kind(), TokenKind::ReservedResult(word) if word == "error") {
                return Err(self.error(
                    "on error compensation requires lowercase on error followed by a direct function call"
                        .into(),
                ));
            }
            self.advance();
            if !matches!(self.peek_kind(), TokenKind::Ident(_))
                || !self.lookahead_is(1, &TokenKind::LParen)
            {
                return Err(self.error(
                    "on error compensation requires a direct function call statement such as on error release_handle(handle);"
                        .into(),
                ));
            }
            let call = self.parse_primary()?;
            let ExprKind::Call { callee, arguments } = call.kind else {
                unreachable!("named on error call prefix")
            };
            if matches!(self.peek_kind(), TokenKind::Ident(word) if word == "or") {
                return Err(self.error(
                    "on error compensation calls must be infallible no-value calls and cannot use or return"
                        .into(),
                ));
            }
            if !self.at(&TokenKind::Semicolon) {
                return Err(self.error(
                    "on error compensation requires a standalone direct function call followed by a semicolon"
                        .into(),
                ));
            }
            let end = self.advance().span.end;
            body.push(ValueStatement::OnError {
                callee,
                arguments,
                span: Span { end, ..span },
            });
        } else if matches!(self.peek_kind(), TokenKind::Ident(_))
            && (self.lookahead_is(1, &TokenKind::Equal)
                || self.lookahead_is(1, &TokenKind::PlusEqual))
        {
            let target_span = self.peek().span;
            let target = self.expect_ident()?;
            // Lower local compound addition assignment to an explicit addition
            // reassignment with accurate target and statement spans so mutability,
            // borrow-conflict, and range-trapping rules remain unified.
            let is_compound_add = if self.at(&TokenKind::PlusEqual) {
                self.advance();
                true
            } else {
                self.expect(&TokenKind::Equal)?;
                false
            };
            let rhs = self.parse_expression(0)?;
            let value = if is_compound_add {
                self.synthesize_compound_add(
                    Expr {
                        kind: ExprKind::Name(target.clone()),
                        span: target_span,
                    },
                    rhs,
                )?
            } else {
                rhs
            };
            let end = self.expect(&TokenKind::Semicolon)?.span.end;
            body.push(ValueStatement::Assign {
                target,
                value,
                span: Span { end, ..span },
            });
        } else if self.at(&TokenKind::Return) {
            self.advance();
            let value = if self.at(&TokenKind::Semicolon) {
                None
            } else {
                Some(self.parse_expression(0)?)
            };
            if !self.at(&TokenKind::Semicolon) {
                return Err(self.error("value-returning Bowfin functions require 'return expression;' with a semicolon".into()));
            }
            let end = self.advance().span.end;
            let span = Span { end, ..span };
            body.push(match value {
                Some(value) => ValueStatement::Return { value, span },
                None => ValueStatement::ReturnNoValue { span },
            });
            if self.at(&TokenKind::Eof) {
                return Err(
                    self.error("unclosed '{' block; expected '}' before end of file".into())
                );
            }
            if !self.at(&TokenKind::RBrace) {
                return Err(self.error("return must terminate its lexical statement block; statements after return are not supported".into()));
            }
        } else if matches!(self.peek_kind(), TokenKind::Ident(_))
            && self.lookahead_is(1, &TokenKind::LParen)
        {
            // Exactly a named call, never an arbitrary expression statement.
            let call = self.parse_primary()?;
            let ExprKind::Call { callee, arguments } = call.kind else {
                unreachable!("named call prefix")
            };
            let end = self.expect(&TokenKind::Semicolon)?.span.end;
            body.push(ValueStatement::CallNoValue {
                callee,
                arguments,
                span: Span { end, ..span },
            });
        } else if matches!(self.peek_kind(), TokenKind::Ident(_))
            && self.lookahead_is(1, &TokenKind::Dot)
        {
            let owner_span = self.peek().span;
            let owner = self.expect_ident()?;
            self.expect(&TokenKind::Dot)?;
            let field_span = self.peek().span;
            if !matches!(self.peek_kind(), TokenKind::Ident(_)) {
                return Err(self.error("field assignment requires a field name after '.'".into()));
            }
            let field = self.expect_ident()?;
            if self.at(&TokenKind::Dot) {
                return Err(
                    self.error("temporary and nested field projection are unsupported".into())
                );
            }
            let target_span = Span {
                end: field_span.end,
                ..owner_span
            };
            // Support compound addition assignment on both mutable owned record
            // locals and exclusive record references by lowering to an explicit
            // field read plus addition while keeping other compound assignments
            // rejected at the operator token.
            let is_compound_add = if self.at(&TokenKind::PlusEqual) {
                self.advance();
                true
            } else if self.at(&TokenKind::Equal) {
                self.advance();
                false
            } else {
                return Err(self.error(
                    "field assignment requires '=' or '+='; other compound assignment and general field expression statements are unsupported"
                        .into(),
                ));
            };
            if self.at(&TokenKind::Semicolon)
                || self.at(&TokenKind::RBrace)
                || self.at(&TokenKind::Eof)
            {
                return Err(self.error("field assignment requires an RHS expression".into()));
            }
            let rhs = self.parse_expression(0)?;
            let value = if is_compound_add {
                self.synthesize_compound_add(
                    Expr {
                        kind: ExprKind::FieldAccess(FieldAccess {
                            binding: owner.clone(),
                            field: field.clone(),
                            field_span,
                            span: target_span,
                        }),
                        span: target_span,
                    },
                    rhs,
                )?
            } else {
                rhs
            };
            let end = self.expect(&TokenKind::Semicolon)?.span.end;
            body.push(ValueStatement::FieldAssign {
                owner,
                field,
                owner_span,
                field_span,
                value,
                span: Span { end, ..span },
            });
        } else {
            return Err(self.error("value-returning Bowfin functions require 'return expression;'; bare expression statements are not supported".into()));
        }
        Ok(())
    }

    // Conditional values are initializer-only, recursively at whole branch results.
    // They deliberately do not participate in the general expression grammar.
    fn parse_initializer(&mut self) -> Result<Expr, ParseError> {
        let _depth = self.enter_depth()?;
        if !self.at(&TokenKind::If) {
            return self.parse_expression(0);
        }
        let span = self.advance().span;
        let condition = self.parse_condition()?;
        self.expect(&TokenKind::LBrace)?;
        let then_value = self.parse_initializer()?;
        self.expect(&TokenKind::RBrace)?;
        if !self.at(&TokenKind::Else) {
            return Err(self.error("conditional initializer requires an else branch".into()));
        }
        self.advance();
        self.expect(&TokenKind::LBrace)?;
        let else_value = self.parse_initializer()?;
        let end = self.expect(&TokenKind::RBrace)?.span.end;
        let expression = Expr {
            kind: ExprKind::IfValue {
                condition: Box::new(condition),
                then_value: Box::new(then_value),
                else_value: Box::new(else_value),
            },
            span: Span { end, ..span },
        };
        self.check_expression_depth(&expression)?;
        Ok(expression)
    }

    // Precedence climbing: only the explicitly authorized operators participate.
    fn parse_expression(&mut self, minimum: u8) -> Result<Expr, ParseError> {
        self.parse_expression_at(minimum, false)
    }
    fn parse_condition(&mut self) -> Result<Expr, ParseError> {
        self.parse_expression_at(0, true)
    }
    fn parse_expression_at(
        &mut self,
        minimum: u8,
        block_boundary: bool,
    ) -> Result<Expr, ParseError> {
        let _depth = self.enter_depth()?;
        let mut left = self.parse_primary_at(block_boundary)?;
        let mut comparison_seen = None;
        while let Some((op, precedence)) = self.binary_operator() {
            if precedence < minimum {
                break;
            }
            let comparison = matches!(op, BinaryOp::LessEqual | BinaryOp::Equal);
            if comparison && comparison_seen == Some(op) {
                return Err(
                    self.error("comparison operators are non-associative; use parentheses".into())
                );
            }
            self.advance();
            let right = self.parse_expression_at(precedence + 1, block_boundary)?;
            let span = Span {
                end: right.span.end,
                ..left.span
            };
            left = Expr {
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                span,
            };
            self.check_expression_depth(&left)?;
            if comparison {
                comparison_seen = Some(op);
            }
        }
        // Before returning to an enclosing clause such as requires, ensures, a
        // control-flow condition, or a statement terminator, check whether the
        // next token is a recognized infix operator that has not yet been
        // implemented in this prototype so the user receives an actionable
        // explanation at the exact operator span rather than a delimiter error.
        self.check_unsupported_infix_operator()?;
        Ok(left)
    }
    // Diagnose recognized but unimplemented infix comparison, arithmetic, and
    // compound assignment tokens that appear immediately after a valid primary
    // or binary subexpression. In valid Bowfin syntax an expression is only
    // followed by an implemented binary operator or a clause/delimiter boundary,
    // so encountering any of these tokens here unambiguously identifies an
    // unsupported operator attempt while leaving Result angle-bracket types,
    // unary dereference, and unary logical negation untouched.
    // Build the desugared binary addition node for ordinary compound addition
    // statements while enforcing bounded-admission expression depth limits on
    // both the synthesized target read and the enclosing addition expression.
    fn synthesize_compound_add(&self, left: Expr, right: Expr) -> Result<Expr, ParseError> {
        // Account for the expression-level frame when bounded::Context is None
        // so desugared += assignments share the exact same combined depth
        // ceiling as explicit x = x + rhs expressions without altering
        // bounded::Context traversal_depth accounting when Some.
        let _depth = if self.context.is_none() {
            Some(self.enter_depth()?)
        } else {
            None
        };
        self.check_expression_depth(&left)?;
        let span = Span {
            end: right.span.end,
            ..left.span
        };
        let combined = Expr {
            kind: ExprKind::Binary {
                op: BinaryOp::Add,
                left: Box::new(left),
                right: Box::new(right),
            },
            span,
        };
        self.check_expression_depth(&combined)?;
        Ok(combined)
    }
    fn check_unsupported_infix_operator(&self) -> Result<(), ParseError> {
        let message = match self.peek_kind() {
            TokenKind::Less => {
                "comparison operator < is not yet supported in this prototype; use <= or =="
            }
            TokenKind::Greater => {
                "comparison operator > is not yet supported in this prototype; use <= or =="
            }
            TokenKind::GreaterEqual => {
                "comparison operator >= is not yet supported in this prototype; use <= or =="
            }
            TokenKind::NotEqual => {
                "comparison operator != is not yet supported in this prototype; use == (or !(left == right)) or <="
            }
            TokenKind::Star => {
                "arithmetic operator * is not yet supported in this prototype; only addition (+) and subtraction (-) are currently supported"
            }
            TokenKind::PlusEqual => {
                "compound assignment += is a statement and cannot be used inside an expression"
            }
            _ => return Ok(()),
        };
        Err(self.error(message.into()))
    }
    fn binary_operator(&self) -> Option<(BinaryOp, u8)> {
        match self.peek_kind() {
            TokenKind::OrOr => Some((BinaryOp::Or, 1)),
            TokenKind::AndAnd => Some((BinaryOp::And, 2)),
            TokenKind::EqualEqual => Some((BinaryOp::Equal, 3)),
            TokenKind::LessEqual => Some((BinaryOp::LessEqual, 4)),
            TokenKind::Plus => Some((BinaryOp::Add, 5)),
            TokenKind::Minus => Some((BinaryOp::Subtract, 5)),
            _ => None,
        }
    }
    fn parse_deref_target(&mut self) -> Result<String, ParseError> {
        self.expect(&TokenKind::Star)?;
        if !matches!(self.peek_kind(), TokenKind::Ident(_)) {
            return Err(self.error("dereference requires a directly named ordinary reference parameter or local; arbitrary expressions and nested dereference are unsupported".into()));
        }
        let reference = self.expect_ident()?;
        if self.at(&TokenKind::LParen) || self.at(&TokenKind::Dot) {
            return Err(self.error("dereference requires a directly named reference; calls and field projection are unsupported".into()));
        }
        Ok(reference)
    }
    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        self.parse_primary_at(false)
    }
    fn parse_primary_at(&mut self, block_boundary: bool) -> Result<Expr, ParseError> {
        let _depth = self.enter_depth()?;
        let start = self.tokens[self.current].span;
        let kind = match self.peek_kind() {
            TokenKind::Ok | TokenKind::Error => {
                let variant_span = self.peek().span;
                let tag = self.parse_result_tag()?;
                self.expect(&TokenKind::LParen)?;
                let payload = Box::new(self.parse_expression(0)?);
                self.expect(&TokenKind::RParen)?;
                ExprKind::ResultConstruct {
                    tag,
                    payload,
                    variant_span,
                }
            }
            TokenKind::True | TokenKind::False => {
                let value = self.at(&TokenKind::True);
                self.advance();
                ExprKind::BoolLiteral(value)
            }
            TokenKind::Number(_) => ExprKind::IntegerLiteral(self.expect_number()?),
            // Distinguish negative integer literals (-5) from general unary
            // negation (-x, -(a + b)) so users receive a direct prototype
            // boundary diagnostic at '-' rather than an integer expectation error.
            TokenKind::Minus => {
                if self.lookahead_is(1, &TokenKind::Number(0)) {
                    ExprKind::IntegerLiteral(self.expect_number()?)
                } else {
                    return Err(self.error(
                        "unary operator - is supported only on integer literals in this prototype; unary negation of general expressions is not yet supported"
                            .into(),
                    ));
                }
            }
            // Report prefix unary plus explicitly at the operator token rather
            // than falling through to a raw token-kind debug error.
            TokenKind::Plus => {
                return Err(
                    self.error("unary operator + is not yet supported in this prototype".into())
                );
            }
            TokenKind::Star => ExprKind::Deref {
                reference: self.parse_deref_target()?,
            },
            TokenKind::Amp => {
                self.advance();
                let kind = if self.at(&TokenKind::Mut) {
                    self.advance();
                    crate::ast::BorrowKind::Mutable
                } else {
                    crate::ast::BorrowKind::Shared
                };
                let target = self.expect_ident()?;
                if self.at(&TokenKind::LParen) || self.at(&TokenKind::Dot) {
                    return Err(self.error("borrowing supports only a direct owned parameter or local name; not calls, fields, or temporaries".into()));
                }
                ExprKind::Borrow { kind, target }
            }
            TokenKind::Not => {
                self.advance();
                ExprKind::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(self.parse_primary_at(block_boundary)?),
                }
            }
            TokenKind::Ident(_) => {
                let construction = self.lookahead_is(1, &TokenKind::LBrace)
                    && (!block_boundary
                        || self.lookahead_is(3, &TokenKind::Colon)
                        || self.lookahead_is(2, &TokenKind::Colon));
                if construction {
                    self.parse_record_construction()?
                } else if self.lookahead_is(1, &TokenKind::Dot) {
                    ExprKind::FieldAccess(self.parse_field_access()?)
                } else {
                    let callee = self.expect_ident()?;
                    if self.at(&TokenKind::LParen) {
                        self.advance();
                        let mut arguments = Vec::new();
                        if !self.at(&TokenKind::RParen) {
                            loop {
                                arguments.push(self.parse_expression(0)?);
                                if !self.at(&TokenKind::Comma) {
                                    break;
                                }
                                self.advance();
                            }
                        }
                        self.expect(&TokenKind::RParen)?;
                        ExprKind::Call { callee, arguments }
                    } else {
                        ExprKind::Name(callee)
                    }
                }
            }
            TokenKind::Old => {
                self.advance();
                self.expect(&TokenKind::LParen)?;
                let inner = self.parse_expression(0)?;
                self.expect(&TokenKind::RParen)?;
                let ExprKind::FieldAccess(field) = inner.kind else {
                    return Err(ParseError {
                        span: inner.span,
                        message: "old(...) supports only the mutable state field in this prototype"
                            .into(),
                    });
                };
                ExprKind::OldField(field)
            }
            TokenKind::LParen => {
                self.advance();
                let expression = self.parse_expression(0)?;
                self.expect(&TokenKind::RParen)?;
                expression.kind
            }
            other => {
                return Err(self.error(format!(
                    "unsupported or malformed expression: {}",
                    other.describe()
                )))
            }
        };
        if self.at(&TokenKind::Dot) {
            return Err(self.error("field access through a temporary or nested projection is unsupported; use a directly named ordinary record owner or reference".into()));
        }
        let expression = Expr {
            kind,
            span: Span {
                end: self.tokens[self.current - 1].span.end,
                ..start
            },
        };
        self.check_expression_depth(&expression)?;
        Ok(expression)
    }

    // Outline record literal parsing into its own frame so deeply nested
    // parenthesized, unary, or call primaries keep a compact stack footprint in
    // unoptimized debug builds.
    #[inline(never)]
    fn parse_record_construction(&mut self) -> Result<ExprKind, ParseError> {
        let record_span = self.tokens[self.current].span;
        let record = self.expect_ident()?;
        self.advance(); // brace, recognized without type-name lookup
        if !matches!(self.peek_kind(), TokenKind::Ident(_)) {
            return Err(self.error(
                "record construction requires at least one named field: initializer".into(),
            ));
        }
        let mut fields = Vec::new();
        loop {
            let start = self.tokens[self.current].span;
            if !matches!(self.peek_kind(), TokenKind::Ident(_)) {
                return Err(
                    self.error("record construction requires a field name after ','".into())
                );
            }
            let name = self.expect_ident()?;
            if !self.at(&TokenKind::Colon) {
                return Err(
                    self.error("record construction requires ':' after the field name".into())
                );
            }
            self.advance();
            if self.at(&TokenKind::RBrace)
                || self.at(&TokenKind::Semicolon)
                || self.at(&TokenKind::Eof)
                || self.at(&TokenKind::Comma)
            {
                return Err(self.error("record construction requires a field initializer".into()));
            }
            let value = self.parse_expression(0)?;
            fields.push(crate::ast::RecordFieldInit {
                name,
                span: Span {
                    end: value.span.end,
                    ..start
                },
                value,
            });
            if self.at(&TokenKind::RBrace) {
                break;
            }
            if self.at(&TokenKind::Semicolon) {
                return Err(self.error("record construction requires ',' between entries; semicolon separators are unsupported".into()));
            }
            if self.at(&TokenKind::Eof) {
                return Err(self.error("record construction requires a closing brace".into()));
            }
            if !self.at(&TokenKind::Comma) {
                return Err(self.error(
                    "record construction requires ',' between entries and a closing brace".into(),
                ));
            }
            self.advance();
            if self.at(&TokenKind::RBrace) {
                break;
            }
        }
        self.advance();
        Ok(ExprKind::RecordConstruct {
            record,
            fields,
            record_span,
        })
    }

    // Parse a top-level verification harness record binding with one or more
    // comma-separated integer-literal field initializers and an optional trailing comma.
    fn parse_binding(&mut self) -> Result<RecordBinding, ParseError> {
        let span = self.expect(&TokenKind::Let)?.span;

        let mutable = self.at(&TokenKind::Mut);
        if mutable {
            self.advance();
        }

        let name = self.expect_ident()?;
        self.expect(&TokenKind::Equal)?;
        let record_type = self.expect_ident()?;
        self.expect(&TokenKind::LBrace)?;
        if self.at(&TokenKind::RBrace) {
            return Err(self.error(
                "record construction requires at least one named field: initializer".into(),
            ));
        }
        let mut fields = Vec::new();
        loop {
            let entry_start = self.tokens[self.current].span;
            let field_name = self.expect_ident()?;
            self.expect(&TokenKind::Colon)?;
            let value = self.expect_number()?;
            let entry_span = Span {
                end: self.tokens[self.current - 1].span.end,
                ..entry_start
            };
            fields.push(HarnessFieldInit {
                name: field_name,
                value,
                span: entry_span,
            });
            if self.at(&TokenKind::RBrace) {
                break;
            }
            if !self.at(&TokenKind::Comma) {
                return Err(self.error(
                    "record construction requires ',' between entries and a closing brace".into(),
                ));
            }
            self.advance();
            if self.at(&TokenKind::RBrace) {
                break;
            }
        }
        self.expect(&TokenKind::RBrace)?;
        self.expect(&TokenKind::Semicolon)?;

        Ok(RecordBinding {
            name,
            mutable,
            record_type,
            fields,
            span,
        })
    }

    fn parse_call(&mut self) -> Result<Call, ParseError> {
        let span = self.tokens[self.current].span;
        let function = self.expect_ident()?;

        self.expect(&TokenKind::LParen)?;
        self.expect(&TokenKind::Amp)?;
        self.expect(&TokenKind::Mut)?;
        let binding = self.expect_ident()?;
        self.expect(&TokenKind::Comma)?;
        let amount = self.expect_number()?;
        self.expect(&TokenKind::RParen)?;
        self.expect(&TokenKind::Semicolon)?;

        Ok(Call {
            function,
            binding,
            amount,
            span,
        })
    }

    fn parse_field_access(&mut self) -> Result<FieldAccess, ParseError> {
        let span = self.tokens[self.current].span;
        let binding = self.expect_ident()?;
        self.expect(&TokenKind::Dot)?;
        let field_span = self.tokens[self.current].span;
        let field = self.expect_ident()?;
        let span = Span {
            end: self.tokens[self.current - 1].span.end,
            ..span
        };
        Ok(FieldAccess {
            binding,
            field,
            field_span,
            span,
        })
    }

    fn expect_ident(&mut self) -> Result<String, ParseError> {
        match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.advance();
                Ok(name)
            }
            TokenKind::Result | TokenKind::Ok | TokenKind::Error | TokenKind::Match | TokenKind::ReservedResult(_) => Err(ParseError { span: self.peek().span, message: "the complete Result, Ok, Error, Err, and match spelling families are reserved and cannot be identifiers".into() }),
            other => Err(self.error(format!("expected identifier, found {}", other.describe()))),
        }
    }

    fn parse_result_tag(&mut self) -> Result<crate::ast::ResultTag, ParseError> {
        let tag = match self.peek_kind() {
            TokenKind::Ok => crate::ast::ResultTag::Ok,
            TokenKind::Error => crate::ast::ResultTag::Error,
            TokenKind::ReservedResult(name) => {
                let canonical = crate::lexer::reserved_result_family(name).unwrap_or("Result");
                return Err(self.error(format!(
                    "noncanonical reserved spelling {name}; use exact {canonical}"
                )));
            }
            _ => {
                return Err(self
                    .error("expected exact Ok(binding), Error(binding), or Err(binding)".into()))
            }
        };
        self.advance();
        Ok(tag)
    }

    fn expect_number(&mut self) -> Result<i64, ParseError> {
        let span = self.tokens[self.current].span;
        // Reject leading unary plus on range bounds and top-level harness
        // integer literals with the same explicit prototype diagnostic used in
        // general expressions.
        if self.at(&TokenKind::Plus) {
            return Err(
                self.error("unary operator + is not yet supported in this prototype".into())
            );
        }
        let negative = self.at(&TokenKind::Minus);
        if negative {
            self.advance();
        }
        match self.peek_kind().clone() {
            TokenKind::Number(value) => {
                self.advance();
                let value = if negative {
                    -(value as i128)
                } else {
                    value as i128
                };
                i64::try_from(value).map_err(|_| ParseError {
                    message: "integer literal is outside the prototype's signed i64 domain".into(),
                    span,
                })
            }
            other => Err(self.error(format!("expected integer, found {}", other.describe()))),
        }
    }

    fn expect(&mut self, expected: &TokenKind) -> Result<Token, ParseError> {
        if self.at(expected) {
            Ok(self.advance().clone())
        } else {
            Err(self.error(format!(
                "unsupported or malformed prototype syntax: expected {}, found {}",
                expected.expected_description(),
                self.peek_kind().describe()
            )))
        }
    }

    fn at(&self, expected: &TokenKind) -> bool {
        same_variant(self.peek_kind(), expected)
    }

    fn lookahead_is(&self, offset: usize, expected: &TokenKind) -> bool {
        self.tokens
            .get(self.current + offset)
            .map(|token| same_variant(&token.kind, expected))
            .unwrap_or(false)
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.current]
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn advance(&mut self) -> &Token {
        let index = self.current;
        if !matches!(&self.tokens[index].kind, TokenKind::Eof) {
            self.current += 1;
        }
        &self.tokens[index]
    }

    fn result_resource_error(&self, failure: crate::bounded::ResourceFailure) -> ParseError {
        if let Some(context) = self.context {
            context.fail(failure);
        }
        ParseError {
            message: failure.resource.into(),
            span: failure.span,
        }
    }

    fn error(&self, message: String) -> ParseError {
        let message = if let TokenKind::ReservedResult(name) = self.peek_kind() {
            format!("noncanonical reserved spelling {name}; use exact {} in its intrinsic position; the whole spelling family is unavailable as an identifier", crate::lexer::reserved_result_family(name).unwrap_or("Result"))
        } else {
            message
        };
        ParseError {
            message,
            span: self.tokens[self.current].span,
        }
    }
}

fn same_variant(left: &TokenKind, right: &TokenKind) -> bool {
    std::mem::discriminant(left) == std::mem::discriminant(right)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    const PROGRAM: &str = r#"
type Percent = range 0..100;

record Battery {
    charge: Percent
}

verified fn consume(
    battery: &mut Battery,
    amount: Percent
)
    requires amount <= battery.charge
    ensures battery.charge == old(battery.charge) - amount
{
    battery.charge -= amount;
}

let mut battery = Battery { charge: 80 };
consume(&mut battery, 90);
"#;

    #[test]
    fn parses_battery_vertical_slice() {
        let tokens = lex(PROGRAM).unwrap();
        let program = parse(&tokens).unwrap();

        assert_eq!(program.ranges[0].name, "Percent");
        assert!(matches!(
            &program.functions[0].as_verified().unwrap().requires.kind,
            ExprKind::Binary {
                op: BinaryOp::LessEqual,
                ..
            }
        ));
        assert!(
            matches!(&program.statements[0], Statement::Binding(binding) if binding.fields.len() == 1 && binding.fields[0].value == 80)
        );
        assert!(matches!(&program.statements[1], Statement::Call(call) if call.amount == 90));
        assert!(matches!(
            &program.functions[0].as_verified().unwrap().ensures.kind,
            ExprKind::Binary {
                op: BinaryOp::Equal,
                ..
            }
        ));
        assert_eq!(program.functions[0].as_verified().unwrap().body.len(), 1);
    }

    // Regression coverage for Issue #294: unclosed '{' blocks at end of file
    // across empty no-value functions, post-return blocks, loop transfers, match
    // statements, and verified function bodies report the missing '}' delimiter
    // directly rather than misdiagnosing no-value functions as bare expressions.
    #[test]
    fn issue_294_unclosed_braces_report_missing_brace_across_ordinary_match_and_verified_blocks() {
        for source in [
            "function init() {
",
            "function f() -> bool { return true;
",
            "function f(flag: bool) { while flag { break;
",
            "function f(flag: bool) -> bool { if flag { return true; } else { return false; }
",
            "function f(r: Result<success: bool, failure: bool>) -> bool { match r {
",
            "function f(r: Result<success: bool, failure: bool>) -> bool { match r { Ok(v) => { return v; } Error(e) => { return e; }
",
            "verified function consume(b: &mutable Battery, a: Percent) requires a <= b.charge ensures b.charge == old(b.charge) - a {
",
        ] {
            let tokens = lex(source).unwrap();
            let err = parse(&tokens).unwrap_err();
            assert!(
                err.message.contains("unclosed '{'"),
                "expected unclosed brace diagnostic for:
{source}
got: {}",
                err.message
            );
            assert!(
                !err.message.contains("bare expression statements"),
                "{}",
                err.message
            );
            assert!(!err.message.as_bytes().contains(&0x60), "{}", err.message);
        }
    }

    // Regression coverage for Issue #294: unary '-' before non-literal
    // expressions reports an explicit prototype boundary at '-', and malformed
    // syntax uses human-readable token descriptions without Rust enum names.
    #[test]
    fn issue_294_unary_negation_and_syntax_errors_use_human_token_descriptions() {
        for (source, expected_substr) in [
            (
                "function neg(x: Percent) -> Percent { return -x; }",
                "unary operator - is supported only on integer literals",
            ),
            (
                "function neg(x: Percent) -> Percent { return -(x + 1); }",
                "unary operator - is supported only on integer literals",
            ),
            (
                "function f() { work() }",
                "expected ';', found '}'",
            ),
            (
                "function f(x: bool { return; }",
                "expected ')', found '{'",
            ),
            (
                "1",
                "integer literal '1'",
            ),
            (
                "verified function bad(b: &mutable Battery, a: Percent) requires a <= b.charge ensures b.charge == old(b.charge) { b.charge = a; }",
                "expected '+=' or '-=', found '='",
            ),
        ] {
            let tokens = lex(source).unwrap();
            let err = parse(&tokens).unwrap_err();
            assert!(
                err.message.contains(expected_substr),
                "source: {source}
expected: {expected_substr}
got: {}",
                err.message
            );
            for raw_enum in [
                "Ident(",
                "Number(",
                "Semicolon",
                "RBrace",
                "LBrace",
                "LParen",
                "RParen",
                "PlusEqual",
                "MinusEqual",
            ] {
                assert!(
                    !err.message.contains(raw_enum),
                    "leaked raw TokenKind Debug string {raw_enum} in: {}",
                    err.message
                );
            }
            assert!(!err.message.as_bytes().contains(&0x60), "{}", err.message);
        }
    }
}
