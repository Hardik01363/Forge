use crate::ast::{
    AstArena, BinaryOp, BlockItem, Declaration, ExprId, ExprKind, ForInit, FunctionDeclaration,
    IncrOp, Program, Statement, UnaryOp,
};

use crate::lexer::{LexError, Lexer, Span, Token, TokenKind};
use std::collections::VecDeque;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedProgram {
    pub program: Program,
    pub arena: AstArena,
}

impl From<LexError> for ParseError {
    fn from(err: LexError) -> Self {
        Self {
            message: err.message,
            span: err.span,
        }
    }
}

//returns the prefix binding power for unary operators.
fn prefix_binding_power(op: &TokenKind) -> Option<((), u8)> {
    match op {
        TokenKind::Minus
        | TokenKind::Tilde
        | TokenKind::Bang
        | TokenKind::PlusPlus
        | TokenKind::MinusMinus => Some(((), 25)),
        _ => None,
    }
}

fn postfix_binding_power(op: &TokenKind) -> Option<(u8, ())> {
    match op {
        TokenKind::PlusPlus | TokenKind::MinusMinus | TokenKind::OpenParen => Some((27, ())),
        _ => None,
    }
}

//returns (left_bp, right_bp) for infix binary operators.
fn infix_binding_power(op: &TokenKind) -> Option<(u8, u8)> {
    match op {
        TokenKind::Star | TokenKind::Slash | TokenKind::Percent => Some((23, 24)),
        TokenKind::Plus | TokenKind::Minus => Some((21, 22)),
        TokenKind::LessLess | TokenKind::GreaterGreater => Some((19, 20)),
        TokenKind::Less | TokenKind::LessEqual | TokenKind::Greater | TokenKind::GreaterEqual => {
            Some((17, 18))
        }
        TokenKind::EqualEqual | TokenKind::BangEqual => Some((15, 16)),
        TokenKind::Amp => Some((13, 14)),
        TokenKind::Caret => Some((11, 12)),
        TokenKind::Pipe => Some((9, 10)),
        TokenKind::AmpAmp => Some((7, 8)),
        TokenKind::PipePipe => Some((5, 6)),
        TokenKind::Question => Some((4, 3)),
        TokenKind::Equal
        | TokenKind::PlusEqual
        | TokenKind::MinusEqual
        | TokenKind::StarEqual
        | TokenKind::SlashEqual
        | TokenKind::PercentEqual
        | TokenKind::AmpEqual
        | TokenKind::PipeEqual
        | TokenKind::CaretEqual
        | TokenKind::LessLessEqual
        | TokenKind::GreaterGreaterEqual => Some((2, 1)),
        _ => None,
    }
}

pub struct Parser<'a> {
    lexer: Lexer<'a>,
    arena: AstArena,
    lookahead: VecDeque<Result<Token, LexError>>,
}

impl<'a> Parser<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            lexer: Lexer::new(source),
            arena: AstArena::new(),
            lookahead: VecDeque::new(),
        }
    }

    fn fill_lookahead(&mut self, idx: usize) {
        while self.lookahead.len() <= idx {
            match self.lexer.next() {
                Some(tok) => self.lookahead.push_back(tok),
                None => break,
            }
        }
    }

    fn peek_kind_at(&mut self, idx: usize) -> Result<&TokenKind, ParseError> {
        self.fill_lookahead(idx);
        match self.lookahead.get(idx) {
            Some(Ok(token)) => Ok(&token.kind),
            Some(Err(err)) => Err(ParseError::from(err.clone())),
            None => Ok(&TokenKind::Eof),
        }
    }

    //returns a reference to the peeked token kind, or EOF if exhausted.
    fn peek_kind(&mut self) -> Result<&TokenKind, ParseError> {
        self.peek_kind_at(0)
    }

    //returns the span of the peeked token.
    fn peek_span(&mut self) -> Span {
        self.fill_lookahead(0);
        match self.lookahead.front() {
            Some(Ok(token)) => token.span,
            Some(Err(err)) => err.span,
            None => Span { start: 0, end: 0 },
        }
    }

    //consumes the current token and advances to the next.
    fn advance(&mut self) -> Result<Token, ParseError> {
        self.fill_lookahead(0);
        match self.lookahead.pop_front() {
            Some(Ok(token)) => Ok(token),
            Some(Err(err)) => Err(ParseError::from(err)),
            None => Ok(Token {
                kind: TokenKind::Eof,
                span: Span { start: 0, end: 0 },
            }),
        }
    }

    //expects the current token to match `expected`, consumes it, or returns an error.
    fn expect(&mut self, expected: &TokenKind) -> Result<Token, ParseError> {
        let span = self.peek_span();
        let token = self.advance()?;
        if &token.kind == expected {
            Ok(token)
        } else {
            Err(ParseError {
                message: format!("expected {expected:?}, found {:?}", token.kind),
                span,
            })
        }
    }

    //convenience entry point to parse a complete expression from source.
    pub fn parse_all(source: &'a str) -> Result<(ExprId, AstArena), ParseError> {
        let mut parser = Self::new(source);
        let root = parser.parse_expression()?;
        parser.expect(&TokenKind::Eof)?;
        Ok((root, parser.arena))
    }

    //parses an expression starting with default minimum binding power (0).
    pub fn parse_expression(&mut self) -> Result<ExprId, ParseError> {
        self.parse_expr_bp(0)
    }

    //the Pratt Parsing loop (parses expressions where operators have at least `min_bp`)
    fn parse_expr_bp(&mut self, min_bp: u8) -> Result<ExprId, ParseError> {
        let token = self.advance()?;
        let mut lhs = match token.kind {
            TokenKind::Constant { value, .. } => {
                self.arena.alloc(ExprKind::Integer(value), token.span)
            }
            TokenKind::FloatConstant { value, .. } => {
                self.arena.alloc(ExprKind::Float(value), token.span)
            }
            TokenKind::Identifier(name) => self.arena.alloc(ExprKind::Identifier(name), token.span),
            TokenKind::OpenParen => {
                let inner = self.parse_expression()?;
                let close = self.expect(&TokenKind::CloseParen)?;
                let span = Span {
                    start: token.span.start,
                    end: close.span.end,
                };
                self.arena.alloc(ExprKind::Grouping(inner), span)
            }
            op => {
                if let Some(((), r_bp)) = prefix_binding_power(&op) {
                    let rhs = self.parse_expr_bp(r_bp)?;
                    let rhs_span = self.arena[rhs].span;
                    let span = Span {
                        start: token.span.start,
                        end: rhs_span.end,
                    };
                    match op {
                        TokenKind::PlusPlus => self.arena.alloc(
                            ExprKind::PrefixIncr {
                                op: IncrOp::Increment,
                                operand: rhs,
                            },
                            span,
                        ),
                        TokenKind::MinusMinus => self.arena.alloc(
                            ExprKind::PrefixIncr {
                                op: IncrOp::Decrement,
                                operand: rhs,
                            },
                            span,
                        ),
                        _ => {
                            let unary_op = match op {
                                TokenKind::Minus => UnaryOp::Negate,
                                TokenKind::Tilde => UnaryOp::Complement,
                                TokenKind::Bang => UnaryOp::Not,
                                _ => unreachable!(),
                            };
                            self.arena.alloc(
                                ExprKind::Unary {
                                    op: unary_op,
                                    operand: rhs,
                                },
                                span,
                            )
                        }
                    }
                } else {
                    return Err(ParseError {
                        message: format!("unexpected token in expression: {op:?}"),
                        span: token.span,
                    });
                }
            }
        };

        loop {
            let next_op = self.peek_kind()?.clone();

            if let Some((l_bp, ())) = postfix_binding_power(&next_op) {
                if l_bp < min_bp {
                    break;
                }
                let op_token = self.advance()?;
                if op_token.kind == TokenKind::OpenParen {
                    let name = match &self.arena[lhs].kind {
                        ExprKind::Identifier(name) => name.clone(),
                        _ => {
                            return Err(ParseError {
                                message: "called object is not a function".to_string(),
                                span: self.arena[lhs].span,
                            });
                        }
                    };
                    let mut args = Vec::new();
                    if self.peek_kind()? != &TokenKind::CloseParen {
                        loop {
                            args.push(self.parse_expression()?);
                            if self.peek_kind()? == &TokenKind::Comma {
                                self.advance()?;
                            } else {
                                break;
                            }
                        }
                    }
                    let close = self.expect(&TokenKind::CloseParen)?;
                    let span = Span {
                        start: self.arena[lhs].span.start,
                        end: close.span.end,
                    };
                    lhs = self
                        .arena
                        .alloc(ExprKind::FunctionCall { name, args }, span);
                    continue;
                }
                let incr_op = match op_token.kind {
                    TokenKind::PlusPlus => IncrOp::Increment,
                    TokenKind::MinusMinus => IncrOp::Decrement,
                    _ => unreachable!(),
                };
                let lhs_span = self.arena[lhs].span;
                let span = Span {
                    start: lhs_span.start,
                    end: op_token.span.end,
                };
                lhs = self.arena.alloc(
                    ExprKind::PostfixIncr {
                        op: incr_op,
                        operand: lhs,
                    },
                    span,
                );
                continue;
            }

            if let Some((l_bp, r_bp)) = infix_binding_power(&next_op) {
                if l_bp < min_bp {
                    break;
                }
                let op_token = self.advance()?;
                if op_token.kind == TokenKind::Question {
                    let then_expr = self.parse_expression()?;
                    self.expect(&TokenKind::Colon)?;
                    let else_expr = self.parse_expr_bp(r_bp)?;
                    let lhs_span = self.arena[lhs].span;
                    let else_span = self.arena[else_expr].span;
                    let span = Span {
                        start: lhs_span.start,
                        end: else_span.end,
                    };
                    lhs = self.arena.alloc(
                        ExprKind::Conditional {
                            condition: lhs,
                            then_expr,
                            else_expr,
                        },
                        span,
                    );
                    continue;
                }
                let rhs = self.parse_expr_bp(r_bp)?;
                let lhs_span = self.arena[lhs].span;
                let rhs_span = self.arena[rhs].span;
                let span = Span {
                    start: lhs_span.start,
                    end: rhs_span.end,
                };

                lhs = if op_token.kind == TokenKind::Equal {
                    self.arena.alloc(
                        ExprKind::Assignment {
                            left: lhs,
                            right: rhs,
                        },
                        span,
                    )
                } else if let Some(compound_op) = match op_token.kind {
                    TokenKind::PlusEqual => Some(BinaryOp::Add),
                    TokenKind::MinusEqual => Some(BinaryOp::Subtract),
                    TokenKind::StarEqual => Some(BinaryOp::Multiply),
                    TokenKind::SlashEqual => Some(BinaryOp::Divide),
                    TokenKind::PercentEqual => Some(BinaryOp::Modulo),
                    TokenKind::AmpEqual => Some(BinaryOp::BitwiseAnd),
                    TokenKind::PipeEqual => Some(BinaryOp::BitwiseOr),
                    TokenKind::CaretEqual => Some(BinaryOp::BitwiseXor),
                    TokenKind::LessLessEqual => Some(BinaryOp::ShiftLeft),
                    TokenKind::GreaterGreaterEqual => Some(BinaryOp::ShiftRight),
                    _ => None,
                } {
                    self.arena.alloc(
                        ExprKind::CompoundAssignment {
                            op: compound_op,
                            left: lhs,
                            right: rhs,
                        },
                        span,
                    )
                } else {
                    let binary_op = match op_token.kind {
                        TokenKind::Plus => BinaryOp::Add,
                        TokenKind::Minus => BinaryOp::Subtract,
                        TokenKind::Star => BinaryOp::Multiply,
                        TokenKind::Slash => BinaryOp::Divide,
                        TokenKind::Percent => BinaryOp::Modulo,
                        TokenKind::Amp => BinaryOp::BitwiseAnd,
                        TokenKind::Pipe => BinaryOp::BitwiseOr,
                        TokenKind::Caret => BinaryOp::BitwiseXor,
                        TokenKind::LessLess => BinaryOp::ShiftLeft,
                        TokenKind::GreaterGreater => BinaryOp::ShiftRight,
                        TokenKind::EqualEqual => BinaryOp::Equal,
                        TokenKind::BangEqual => BinaryOp::NotEqual,
                        TokenKind::Less => BinaryOp::LessThan,
                        TokenKind::LessEqual => BinaryOp::LessOrEqual,
                        TokenKind::Greater => BinaryOp::GreaterThan,
                        TokenKind::GreaterEqual => BinaryOp::GreaterOrEqual,
                        TokenKind::AmpAmp => BinaryOp::LogicalAnd,
                        TokenKind::PipePipe => BinaryOp::LogicalOr,
                        _ => unreachable!(),
                    };
                    self.arena.alloc(
                        ExprKind::Binary {
                            op: binary_op,
                            left: lhs,
                            right: rhs,
                        },
                        span,
                    )
                };
                continue;
            }
            break;
        }

        Ok(lhs)
    }

    //parses a complete C translation unit (program).
    pub fn parse_program(source: &'a str) -> Result<ParsedProgram, ParseError> {
        let mut parser = Self::new(source);
        let program = parser.parse_translation_unit()?;
        parser.expect(&TokenKind::Eof)?;
        Ok(ParsedProgram {
            program,
            arena: parser.arena,
        })
    }

    //<program> ::= { <function-declaration> }
    fn parse_translation_unit(&mut self) -> Result<Program, ParseError> {
        let mut functions = Vec::new();
        while self.peek_kind()? != &TokenKind::Eof {
            functions.push(self.parse_function_declaration()?);
        }
        Ok(Program { functions })
    }

    //<function-declaration> ::= "int" <identifier> "(" <param-list> ")" ( <block> | ";" )
    fn parse_function_declaration(&mut self) -> Result<FunctionDeclaration, ParseError> {
        let start_span = self.peek_span();
        self.expect(&TokenKind::Int)?;
        let name_token = self.advance()?;
        let name = match name_token.kind {
            TokenKind::Identifier(name) => name,
            other => {
                return Err(ParseError {
                    message: format!("expected function name, found {other:?}"),
                    span: name_token.span,
                });
            }
        };
        self.expect(&TokenKind::OpenParen)?;
        let params = self.parse_param_list()?;
        self.expect(&TokenKind::CloseParen)?;
        let (body, end_pos) = if self.peek_kind()? == &TokenKind::Semicolon {
            let semi = self.advance()?;
            (None, semi.span.end)
        } else {
            let (items, block_span) = self.parse_block()?;
            (Some(items), block_span.end)
        };
        let span = Span {
            start: start_span.start,
            end: end_pos,
        };
        Ok(FunctionDeclaration {
            name,
            params,
            body,
            span,
        })
    }

    //<param-list> ::= "void" | "int" <identifier> { "," "int" <identifier> }
    fn parse_param_list(&mut self) -> Result<Vec<String>, ParseError> {
        if self.peek_kind()? == &TokenKind::Void {
            self.advance()?;
            return Ok(Vec::new());
        }
        let mut params = Vec::new();
        if self.peek_kind()? == &TokenKind::Int {
            loop {
                self.advance()?; //consume 'int'
                let param_tok = self.advance()?;
                match param_tok.kind {
                    TokenKind::Identifier(name) => params.push(name),
                    other => {
                        return Err(ParseError {
                            message: format!("expected parameter name, found {other:?}"),
                            span: param_tok.span,
                        });
                    }
                }
                if self.peek_kind()? == &TokenKind::Comma {
                    self.advance()?;
                } else {
                    break;
                }
            }
            Ok(params)
        } else {
            Err(ParseError {
                message: format!(
                    "expected parameter type or 'void', found {:?}",
                    self.peek_kind()?
                ),
                span: self.peek_span(),
            })
        }
    }

    //<block> ::= "{" { <block-item> } "}"
    fn parse_block(&mut self) -> Result<(Vec<BlockItem>, Span), ParseError> {
        let open = self.expect(&TokenKind::OpenBrace)?;
        let mut items = Vec::new();
        while !matches!(self.peek_kind()?, TokenKind::CloseBrace | TokenKind::Eof) {
            items.push(self.parse_block_item()?);
        }
        let close = self.expect(&TokenKind::CloseBrace)?;
        let span = Span {
            start: open.span.start,
            end: close.span.end,
        };
        Ok((items, span))
    }

    //<block-item> ::= <function-declaration> | <declaration> | <statement>
    fn parse_block_item(&mut self) -> Result<BlockItem, ParseError> {
        if self.peek_kind()? == &TokenKind::Int {
            // Look ahead past `int <ident>`: if `(`, it's a local function declaration
            if self.peek_kind_at(2)? == &TokenKind::OpenParen {
                Ok(BlockItem::FunDecl(self.parse_function_declaration()?))
            } else {
                Ok(BlockItem::Declaration(self.parse_declaration()?))
            }
        } else {
            Ok(BlockItem::Statement(self.parse_statement()?))
        }
    }

    //<declaration> ::= "int" <identifier> [ "=" <exp> ] ";"
    fn parse_declaration(&mut self) -> Result<Declaration, ParseError> {
        let start_span = self.peek_span();
        self.expect(&TokenKind::Int)?;

        let name_token = self.advance()?;
        let name = match name_token.kind {
            TokenKind::Identifier(name) => name,
            other => {
                return Err(ParseError {
                    message: format!("expected variable name, found {other:?}"),
                    span: name_token.span,
                });
            }
        };

        let init = if self.peek_kind()? == &TokenKind::Equal {
            self.advance()?;
            Some(self.parse_expression()?)
        } else {
            None
        };

        let semi = self.expect(&TokenKind::Semicolon)?;
        let span = Span {
            start: start_span.start,
            end: semi.span.end,
        };

        Ok(Declaration { name, init, span })
    }

    //<statement> ::= "return" <exp> ";"
    //              | "if" "(" <exp> ")" <statement> [ "else" <statement> ]
    //              | "goto" <identifier> ";"
    //              | <identifier> ":" <statement>
    //              | ";"
    //              | <exp> ";"
    fn parse_statement(&mut self) -> Result<Statement, ParseError> {
        //match self.peek_kind()? borrows self mutably for the match scrutinee, so calling self.peek_kind_at(1)? inside the match guard would fail borrow checking (cannot borrow *self as mutable more than once). To avoid that cleanly, i check the 2-token pattern before the match.
        if matches!(self.peek_kind()?, TokenKind::Identifier(_))
            && self.peek_kind_at(1)? == &TokenKind::Colon
        {
            let label = match self.advance()?.kind {
                TokenKind::Identifier(name) => name,
                _ => unreachable!(),
            };
            self.advance()?; //consume ':'
            let statement = Box::new(self.parse_statement()?);
            return Ok(Statement::Labeled { label, statement });
        }

        //self.peek_kind()? == &TokenKind::Identifier(String::new()) unreachable because Identifier compares inner String; match below instead

        match self.peek_kind()? {
            TokenKind::Return => {
                self.advance()?;
                let expr = self.parse_expression()?;
                self.expect(&TokenKind::Semicolon)?;
                Ok(Statement::Return(expr))
            }
            TokenKind::If => {
                self.advance()?;
                self.expect(&TokenKind::OpenParen)?;
                let condition = self.parse_expression()?;
                self.expect(&TokenKind::CloseParen)?;
                let then_branch = Box::new(self.parse_statement()?);
                let else_branch = if self.peek_kind()? == &TokenKind::Else {
                    self.advance()?;
                    Some(Box::new(self.parse_statement()?))
                } else {
                    None
                };
                Ok(Statement::If {
                    condition,
                    then_branch,
                    else_branch,
                })
            }
            TokenKind::Goto => {
                self.advance()?;
                let label_token = self.advance()?;
                let label = match label_token.kind {
                    TokenKind::Identifier(name) => name,
                    other => {
                        return Err(ParseError {
                            message: format!("expected label name after goto, found {other:?}"),
                            span: label_token.span,
                        });
                    }
                };
                self.expect(&TokenKind::Semicolon)?;
                Ok(Statement::Goto(label))
            }
            TokenKind::Semicolon => {
                self.advance()?;
                Ok(Statement::Null)
            }
            TokenKind::OpenBrace => {
                let (items, _) = self.parse_block()?;
                Ok(Statement::Compound(items))
            }
            TokenKind::Break => {
                self.advance()?;
                self.expect(&TokenKind::Semicolon)?;
                Ok(Statement::Break(None))
            }
            TokenKind::Continue => {
                self.advance()?;
                self.expect(&TokenKind::Semicolon)?;
                Ok(Statement::Continue(None))
            }
            TokenKind::While => {
                self.advance()?;
                self.expect(&TokenKind::OpenParen)?;
                let condition = self.parse_expression()?;
                self.expect(&TokenKind::CloseParen)?;
                let body = Box::new(self.parse_statement()?);
                Ok(Statement::While {
                    condition,
                    body,
                    break_label: None,
                    continue_label: None,
                })
            }
            TokenKind::Do => {
                self.advance()?;
                let body = Box::new(self.parse_statement()?);
                self.expect(&TokenKind::While)?;
                self.expect(&TokenKind::OpenParen)?;
                let condition = self.parse_expression()?;
                self.expect(&TokenKind::CloseParen)?;
                self.expect(&TokenKind::Semicolon)?;
                Ok(Statement::DoWhile {
                    body,
                    condition,
                    break_label: None,
                    continue_label: None,
                })
            }
            TokenKind::For => {
                self.advance()?;
                self.expect(&TokenKind::OpenParen)?;
                let init = self.parse_for_init()?;
                let condition = self.parse_optional_expression(&TokenKind::Semicolon)?;
                let post = self.parse_optional_expression(&TokenKind::CloseParen)?;
                let body = Box::new(self.parse_statement()?);
                Ok(Statement::For {
                    init,
                    condition,
                    post,
                    body,
                    break_label: None,
                    continue_label: None,
                })
            }
            TokenKind::Switch => {
                self.advance()?;
                self.expect(&TokenKind::OpenParen)?;
                let expr = self.parse_expression()?;
                self.expect(&TokenKind::CloseParen)?;
                let body = Box::new(self.parse_statement()?);
                Ok(Statement::Switch {
                    expr,
                    body,
                    cases: Vec::new(),
                    default_label: None,
                    break_label: None,
                })
            }
            TokenKind::Case => {
                self.advance()?;
                let expr = self.parse_expression()?;
                self.expect(&TokenKind::Colon)?;
                let statement = Box::new(self.parse_statement()?);
                Ok(Statement::Case {
                    expr,
                    label: None,
                    statement,
                })
            }
            TokenKind::Default => {
                self.advance()?;
                self.expect(&TokenKind::Colon)?;
                let statement = Box::new(self.parse_statement()?);
                Ok(Statement::Default {
                    label: None,
                    statement,
                })
            }
            _ => {
                let expr = self.parse_expression()?;
                self.expect(&TokenKind::Semicolon)?;
                Ok(Statement::Expression(expr))
            }
        }
    }

    //<for-init> ::= <declaration> | [ <exp> ] ";"
    fn parse_for_init(&mut self) -> Result<ForInit, ParseError> {
        if self.peek_kind()? == &TokenKind::Int {
            Ok(ForInit::Declaration(self.parse_declaration()?))
        } else {
            Ok(ForInit::Expression(
                self.parse_optional_expression(&TokenKind::Semicolon)?,
            ))
        }
    }

    //parses an optional expression terminated by `terminator` (e.g., `;` or `)`),
    //consuming the terminator in both cases.
    fn parse_optional_expression(
        &mut self,
        terminator: &TokenKind,
    ) -> Result<Option<ExprId>, ParseError> {
        if self.peek_kind()? == terminator {
            self.advance()?;
            Ok(None)
        } else {
            let expr = self.parse_expression()?;
            self.expect(terminator)?;
            Ok(Some(expr))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_integer_literal() {
        let (root, arena) = Parser::parse_all("42").unwrap();
        assert_eq!(arena[root].kind, ExprKind::Integer(42));
    }

    #[test]
    fn parses_unary_prefix_expression() {
        let (root, arena) = Parser::parse_all("-42").unwrap();
        match &arena[root].kind {
            ExprKind::Unary { op, operand } => {
                assert_eq!(*op, UnaryOp::Negate);
                assert_eq!(arena[*operand].kind, ExprKind::Integer(42));
            }
            other => panic!("expected Unary, got {other:?}"),
        }
    }

    #[test]
    fn binary_precedence_multiplication_binds_tighter_than_addition() {
        //1 + 2 * 3 should parse as 1 + (2 * 3)
        let (root, arena) = Parser::parse_all("1 + 2 * 3").unwrap();
        match &arena[root].kind {
            ExprKind::Binary { op, left, right } => {
                assert_eq!(*op, BinaryOp::Add);
                assert_eq!(arena[*left].kind, ExprKind::Integer(1));
                //right must be 2 * 3
                match &arena[*right].kind {
                    ExprKind::Binary { op, left, right } => {
                        assert_eq!(*op, BinaryOp::Multiply);
                        assert_eq!(arena[*left].kind, ExprKind::Integer(2));
                        assert_eq!(arena[*right].kind, ExprKind::Integer(3));
                    }
                    other => panic!("expected right hand side to be Multiply, got {other:?}"),
                }
            }
            other => panic!("expected Binary Add, got {other:?}"),
        }
    }

    #[test]
    fn binary_left_associative_subtraction() {
        //1 - 2 - 3 should parse as (1 - 2) - 3
        let (root, arena) = Parser::parse_all("1 - 2 - 3").unwrap();
        match &arena[root].kind {
            ExprKind::Binary { op, left, right } => {
                assert_eq!(*op, BinaryOp::Subtract);
                assert_eq!(arena[*right].kind, ExprKind::Integer(3));
                //left must be 1 - 2
                match &arena[*left].kind {
                    ExprKind::Binary { op, left, right } => {
                        assert_eq!(*op, BinaryOp::Subtract);
                        assert_eq!(arena[*left].kind, ExprKind::Integer(1));
                        assert_eq!(arena[*right].kind, ExprKind::Integer(2));
                    }
                    other => panic!("expected left hand side to be Subtract, got {other:?}"),
                }
            }
            other => panic!("expected Binary Subtract, got {other:?}"),
        }
    }

    #[test]
    fn parenthesized_expression_overrides_precedence() {
        //(1 + 2) * 3
        let (root, arena) = Parser::parse_all("(1 + 2) * 3").unwrap();
        match &arena[root].kind {
            ExprKind::Binary { op, left, right } => {
                assert_eq!(*op, BinaryOp::Multiply);
                assert_eq!(arena[*right].kind, ExprKind::Integer(3));
                match &arena[*left].kind {
                    ExprKind::Grouping(inner) => match &arena[*inner].kind {
                        ExprKind::Binary { op, left, right } => {
                            assert_eq!(*op, BinaryOp::Add);
                            assert_eq!(arena[*left].kind, ExprKind::Integer(1));
                            assert_eq!(arena[*right].kind, ExprKind::Integer(2));
                        }
                        other => panic!("expected Add to be inside grouping, got {other:?}"),
                    },
                    other => panic!("expected Grouping, got {other:?}"),
                }
            }
            other => panic!("expected Multiply, got {other:?}"),
        }
    }

    #[test]
    fn snapshot_precedence_and_associativity() {
        let (root, arena) = Parser::parse_all("1 + 2 * 3 - 4 / 5").unwrap();
        insta::assert_snapshot!(arena.dump_tree(root), @r"
        BinaryOperator '-'
          BinaryOperator '+'
            IntegerLiteral 1
            BinaryOperator '*'
              IntegerLiteral 2
              IntegerLiteral 3
          BinaryOperator '/'
            IntegerLiteral 4
            IntegerLiteral 5
        ");
    }

    #[test]
    fn snapshot_parenthesized_nested_unary() {
        let (root, arena) = Parser::parse_all("-!(x + 2)").unwrap();
        insta::assert_snapshot!(arena.dump_tree(root), @r"
        UnaryOperator '-'
          UnaryOperator '!'
            ParenExpr
              BinaryOperator '+'
                DeclRefExpr 'x'
                IntegerLiteral 2
        ");
    }

    #[test]
    fn parses_minimal_main_function() {
        let src = "int main(void) {\n    return 42;\n}";
        let parsed = Parser::parse_program(src).unwrap();
        let func = &parsed.program.functions[0];
        assert_eq!(func.name, "main");
        let body = func.body.as_ref().unwrap();
        assert_eq!(body.len(), 1);
        match &body[0] {
            BlockItem::Statement(Statement::Return(expr_id)) => {
                assert_eq!(parsed.arena[*expr_id].kind, ExprKind::Integer(42));
            }
            other => panic!("expected Return statement, got {other:?}"),
        }
    }

    #[test]
    fn rejects_missing_return_semicolon() {
        let src = "int main(void) { return 42 }";
        let err = Parser::parse_program(src).unwrap_err();
        assert!(err.message.contains("expected Semicolon"));
    }

    #[test]
    fn rejects_missing_closing_brace() {
        let src = "int main(void) { return 42;";
        let err = Parser::parse_program(src).unwrap_err();
        assert!(err.message.contains("expected CloseBrace"));
    }

    #[test]
    fn parses_relational_and_equality_precedence() {
        //1 + 2 < 3 * 4 == 5 != 6 && 7 || 8
        //above expr should should parse as:
        //(((((1 + 2) < (3 * 4)) == 5) != 6) && 7) || 8
        let (root, arena) = Parser::parse_all("1 + 2 < 3 * 4").unwrap();
        match &arena[root].kind {
            ExprKind::Binary { op, left, right } => {
                assert_eq!(*op, BinaryOp::LessThan);
                assert!(matches!(
                    arena[*left].kind,
                    ExprKind::Binary {
                        op: BinaryOp::Add,
                        ..
                    }
                ));
                assert!(matches!(
                    arena[*right].kind,
                    ExprKind::Binary {
                        op: BinaryOp::Multiply,
                        ..
                    }
                ));
            }
            other => panic!("expected LessThan, got {other:?}"),
        }
    }

    #[test]
    fn parses_logical_and_or_precedence() {
        //a && b || c should parse as (a && b) || c
        let (root, arena) = Parser::parse_all("1 && 2 || 3").unwrap();
        match &arena[root].kind {
            ExprKind::Binary { op, left, right } => {
                assert_eq!(*op, BinaryOp::LogicalOr);
                assert!(matches!(
                    arena[*left].kind,
                    ExprKind::Binary {
                        op: BinaryOp::LogicalAnd,
                        ..
                    }
                ));
                assert_eq!(arena[*right].kind, ExprKind::Integer(3));
            }
            other => panic!("expected LogicalOr, got {other:?}"),
        }
    }

    #[test]
    fn parses_right_associative_assignment() {
        // a = b = 5 should parse as a = (b = 5)
        let (root, arena) = Parser::parse_all("a = b = 5").unwrap();
        match &arena[root].kind {
            ExprKind::Assignment { left, right } => {
                assert_eq!(arena[*left].kind, ExprKind::Identifier("a".to_string()));
                match &arena[*right].kind {
                    ExprKind::Assignment { left, right } => {
                        assert_eq!(arena[*left].kind, ExprKind::Identifier("b".to_string()));
                        assert_eq!(arena[*right].kind, ExprKind::Integer(5));
                    }
                    other => panic!("expected nested Assignment, got {other:?}"),
                }
            }
            other => panic!("expected Assignment, got {other:?}"),
        }
    }

    #[test]
    fn parses_declarations_and_null_statements() {
        let src = "int main(void) { int a; int b = 3; ; a = b; return a; }";
        let parsed = Parser::parse_program(src).unwrap();
        let body = &parsed.program.functions[0].body.as_ref().unwrap();
        assert_eq!(body.len(), 5);
        assert!(matches!(
            body[0],
            BlockItem::Declaration(Declaration { init: None, .. })
        ));
        assert!(matches!(
            body[1],
            BlockItem::Declaration(Declaration { init: Some(_), .. })
        ));
        assert!(matches!(body[2], BlockItem::Statement(Statement::Null)));
        assert!(matches!(
            body[3],
            BlockItem::Statement(Statement::Expression(_))
        ));
        assert!(matches!(
            body[4],
            BlockItem::Statement(Statement::Return(_))
        ));
    }

    #[test]
    fn parses_right_associative_ternary_conditional() {
        //1 ? 2 : 3 ? 4 : 5 -> 1 ? 2 : (3 ? 4 : 5)
        let (root, arena) = Parser::parse_all("1 ? 2 : 3 ? 4 : 5").unwrap();
        match &arena[root].kind {
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                assert_eq!(arena[*condition].kind, ExprKind::Integer(1));
                assert_eq!(arena[*then_expr].kind, ExprKind::Integer(2));
                assert!(matches!(
                    arena[*else_expr].kind,
                    ExprKind::Conditional { .. }
                ));
            }
            other => panic!("expected Conditional, got {other:?}"),
        }
    }

    #[test]
    fn parses_if_else_and_goto_labels() {
        let src = "int main(void) { if (1) goto done; else return 0; done: return 42; }";
        let parsed = Parser::parse_program(src).unwrap();
        assert_eq!(parsed.program.functions[0].body.as_ref().unwrap().len(), 2);
        assert!(matches!(
            parsed.program.functions[0].body.as_ref().unwrap()[0],
            BlockItem::Statement(Statement::If {
                else_branch: Some(_),
                ..
            })
        ));
        assert!(matches!(
            parsed.program.functions[0].body.as_ref().unwrap()[1],
            BlockItem::Statement(Statement::Labeled { .. })
        ));
    }

    #[test]
    fn parses_while_do_while_and_for_loops() {
        let src = "int main(void) { while (1) break; do continue; while (0); for (int i = 0; i < 3; i++) ; return 0; }";
        let parsed = Parser::parse_program(src).unwrap();
        let body = &parsed.program.functions[0].body.as_ref().unwrap();
        assert_eq!(body.len(), 4);
        assert!(matches!(
            body[0],
            BlockItem::Statement(Statement::While { .. })
        ));
        assert!(matches!(
            body[1],
            BlockItem::Statement(Statement::DoWhile { .. })
        ));
        assert!(matches!(
            body[2],
            BlockItem::Statement(Statement::For { .. })
        ));
    }

    #[test]
    fn parses_switch_case_and_default() {
        let src = "int main(void) { switch (1) { case 1: break; default: return 0; } }";
        let parsed = Parser::parse_program(src).unwrap();
        assert!(matches!(
            parsed.program.functions[0].body.as_ref().unwrap()[0],
            BlockItem::Statement(Statement::Switch { .. })
        ));
    }

    #[test]
    fn parses_multiple_functions_and_calls() {
        let src = "int add(int a, int b) { return a + b; } int main(void) { return add(2, 3); }";
        let parsed = Parser::parse_program(src).unwrap();
        assert_eq!(parsed.program.functions.len(), 2);
        assert_eq!(parsed.program.functions[0].params, vec!["a", "b"]);
    }
}
