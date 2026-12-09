use crate::ast::{
    AstArena, BinaryOp, BlockItem, Declaration, ExprId, ExprKind, ForInit, Statement, UnaryOp,
};
use crate::lexer::Span;
use crate::parser::ParsedProgram;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticError {
    pub message: String,
    pub span: Span,
}

struct SwitchContext {
    cases: Vec<(i64, String)>,
    seen_values: HashSet<i64>,
    default_label: Option<String>,
}

pub struct Resolver<'a> {
    arena: &'a mut AstArena,
    function_name: String,
    scopes: Vec<HashMap<String, String>>,
    label_map: HashMap<String, String>,
    pending_gotos: Vec<String>,
    break_stack: Vec<String>,
    continue_stack: Vec<String>,
    switch_stack: Vec<SwitchContext>,
    counter: usize,
}

impl<'a> Resolver<'a> {
    pub fn new(arena: &'a mut AstArena, function_name: String) -> Self {
        Self {
            arena,
            function_name,
            scopes: vec![HashMap::new()],
            label_map: HashMap::new(),
            pending_gotos: Vec::new(),
            break_stack: Vec::new(),
            continue_stack: Vec::new(),
            switch_stack: Vec::new(),
            counter: 0,
        }
    }

    //generates a unique internal name for a declared variable (e.g., "x.0").
    fn make_unique_name(&mut self, name: &str) -> String {
        let unique = format!("{name}.{}", self.counter);
        self.counter += 1;
        unique
    }

    fn make_control_label(&mut self, prefix: &str) -> String {
        let id = self.counter;
        self.counter += 1;
        format!(".L{prefix}.{id}")
    }

    fn lookup_var(&self, name: &str) -> Option<&String> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn eval_const_expr(&self, expr_id: ExprId) -> Result<i64, SemanticError> {
        let node = &self.arena[expr_id];
        match &node.kind {
            ExprKind::Integer(v) => Ok(*v as i32 as i64),
            ExprKind::Grouping(inner) => self.eval_const_expr(*inner),
            ExprKind::Unary { op, operand } => {
                let v = self.eval_const_expr(*operand)? as i32;
                let res = match op {
                    UnaryOp::Negate => v.wrapping_neg(),
                    UnaryOp::Complement => !v,
                    UnaryOp::Not => i32::from(v == 0),
                };
                Ok(res as i64)
            }
            ExprKind::Binary { op, left, right } => {
                let l = self.eval_const_expr(*left)? as i32;
                let r = self.eval_const_expr(*right)? as i32;
                let res = match op {
                    BinaryOp::Add => l.wrapping_add(r),
                    BinaryOp::Subtract => l.wrapping_sub(r),
                    BinaryOp::Multiply => l.wrapping_mul(r),
                    BinaryOp::Divide => {
                        if r == 0 {
                            return Err(SemanticError {
                                message: "division by zero in constant expression".to_string(),
                                span: node.span,
                            });
                        }
                        l.wrapping_div(r)
                    }
                    BinaryOp::Modulo => {
                        if r == 0 {
                            return Err(SemanticError {
                                message: "modulo by zero in constant expression".to_string(),
                                span: node.span,
                            });
                        }
                        l.wrapping_rem(r)
                    }
                    BinaryOp::BitwiseAnd => l & r,
                    BinaryOp::BitwiseOr => l | r,
                    BinaryOp::BitwiseXor => l ^ r,
                    BinaryOp::ShiftLeft => l.wrapping_shl(r as u32),
                    BinaryOp::ShiftRight => l.wrapping_shr(r as u32),
                    BinaryOp::Equal => i32::from(l == r),
                    BinaryOp::NotEqual => i32::from(l != r),
                    BinaryOp::LessThan => i32::from(l < r),
                    BinaryOp::LessOrEqual => i32::from(l <= r),
                    BinaryOp::GreaterThan => i32::from(l > r),
                    BinaryOp::GreaterOrEqual => i32::from(l >= r),
                    BinaryOp::LogicalAnd => i32::from(l != 0 && r != 0),
                    BinaryOp::LogicalOr => i32::from(l != 0 || r != 0),
                };
                Ok(res as i64)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                if self.eval_const_expr(*condition)? != 0 {
                    self.eval_const_expr(*then_expr)
                } else {
                    self.eval_const_expr(*else_expr)
                }
            }
            _ => Err(SemanticError {
                message: "case expression must be an integer constant expression".to_string(),
                span: node.span,
            }),
        }
    }

    fn resolve_block(&mut self, items: &mut [BlockItem]) -> Result<(), SemanticError> {
        self.scopes.push(HashMap::new());
        for item in items {
            self.resolve_block_item(item)?;
        }
        self.scopes.pop();
        Ok(())
    }

    //resolves all variables and validates semantics across a parsed program.
    pub fn resolve_program(parsed: &mut ParsedProgram) -> Result<(), SemanticError> {
        let func_name = parsed.program.function.name.clone();
        let mut resolver = Resolver::new(&mut parsed.arena, func_name);
        for item in &mut parsed.program.function.body {
            resolver.resolve_block_item(item)?;
        }
        //verify all goto targets were declared somewhere in the function
        for target in &resolver.pending_gotos {
            if !resolver.label_map.contains_key(target) {
                return Err(SemanticError {
                    message: format!("undeclared label '{target}'"),
                    span: Span { start: 0, end: 0 },
                });
            }
        }
        Ok(())
    }

    fn resolve_block_item(&mut self, item: &mut BlockItem) -> Result<(), SemanticError> {
        match item {
            BlockItem::Declaration(decl) => self.resolve_declaration(decl),
            BlockItem::Statement(stmt) => self.resolve_statement(stmt),
        }
    }

    fn resolve_declaration(&mut self, decl: &mut Declaration) -> Result<(), SemanticError> {
        let current_scope = self.scopes.last().expect("at least one active scope");
        if current_scope.contains_key(&decl.name) {
            return Err(SemanticError {
                message: format!("duplicate declaration of variable '{}'", decl.name),
                span: decl.span,
            });
        }

        let unique_name = self.make_unique_name(&decl.name);
        self.scopes
            .last_mut()
            .expect("at least one active scope")
            .insert(decl.name.clone(), unique_name.clone());
        decl.name = unique_name;

        if let Some(init_id) = decl.init {
            self.resolve_expr(init_id)?;
        }

        Ok(())
    }

    fn resolve_statement(&mut self, stmt: &mut Statement) -> Result<(), SemanticError> {
        match stmt {
            Statement::Return(expr_id) | Statement::Expression(expr_id) => {
                self.resolve_expr(*expr_id)
            }
            Statement::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.resolve_expr(*condition)?;
                self.resolve_statement(then_branch)?;
                if let Some(else_stmt) = else_branch {
                    self.resolve_statement(else_stmt)?;
                }
                Ok(())
            }
            Statement::Labeled { label, statement } => {
                if self.label_map.contains_key(label) {
                    return Err(SemanticError {
                        message: format!("duplicate label '{label}'"),
                        span: Span { start: 0, end: 0 },
                    });
                }
                let resolved = format!(".Luser.{}.{label}", self.function_name);
                self.label_map.insert(label.clone(), resolved.clone());
                *label = resolved;
                self.resolve_statement(statement)
            }
            Statement::Goto(target) => {
                self.pending_gotos.push(target.clone());
                *target = format!(".Luser.{}.{target}", self.function_name);
                Ok(())
            }
            Statement::Null => Ok(()),
            Statement::Compound(items) => self.resolve_block(items),
        }
    }

    fn is_lvalue(&self, expr_id: ExprId) -> bool {
        match &self.arena[expr_id].kind {
            ExprKind::Identifier(_) => true,
            ExprKind::Grouping(inner) => self.is_lvalue(*inner),
            _ => false,
        }
    }

    fn resolve_expr(&mut self, expr_id: ExprId) -> Result<(), SemanticError> {
        //clone kind to avoid holding an immutable borrow on `self.arena` while recursing
        let kind = self.arena[expr_id].kind.clone();
        let span = self.arena[expr_id].span;

        match kind {
            ExprKind::Integer(_) | ExprKind::Float(_) => Ok(()),
            ExprKind::Identifier(name) => {
                if let Some(unique_name) = self.lookup_var(&name).cloned() {
                    self.arena[expr_id].kind = ExprKind::Identifier(unique_name);
                    Ok(())
                } else {
                    Err(SemanticError {
                        message: format!("undeclared variable '{name}'"),
                        span,
                    })
                }
            }
            ExprKind::Unary { operand, .. } => self.resolve_expr(operand),
            ExprKind::Binary { left, right, .. } => {
                self.resolve_expr(left)?;
                self.resolve_expr(right)
            }
            ExprKind::Grouping(inner) => self.resolve_expr(inner),
            ExprKind::Assignment { left, right } => {
                if !self.is_lvalue(left) {
                    return Err(SemanticError {
                        message: "invalid lvalue in assignment".to_string(),
                        span: self.arena[left].span,
                    });
                }
                self.resolve_expr(left)?;
                self.resolve_expr(right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.resolve_expr(condition)?;
                self.resolve_expr(then_expr)?;
                self.resolve_expr(else_expr)
            }
            ExprKind::CompoundAssignment { left, right, .. } => {
                if !self.is_lvalue(left) {
                    return Err(SemanticError {
                        message: "invalid lvalue in compound assignment".to_string(),
                        span: self.arena[left].span,
                    });
                }
                self.resolve_expr(left)?;
                self.resolve_expr(right)
            }
            ExprKind::PrefixIncr { operand, .. } | ExprKind::PostfixIncr { operand, .. } => {
                if !self.is_lvalue(operand) {
                    return Err(SemanticError {
                        message: "invalid lvalue in increment/decrement".to_string(),
                        span: self.arena[operand].span,
                    });
                }
                self.resolve_expr(operand)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::Parser;

    #[test]
    fn resolves_and_renames_declared_variables() {
        let src = "int main(void) { int a = 5; a = a + 1; return a; }";
        let mut parsed = Parser::parse_program(src).unwrap();
        Resolver::resolve_program(&mut parsed).unwrap();

        match &parsed.program.function.body[0] {
            BlockItem::Declaration(decl) => assert_eq!(decl.name, "a.0"),
            other => panic!("expected Declaration, got {other:?}"),
        }
        match &parsed.program.function.body[2] {
            BlockItem::Statement(Statement::Return(expr_id)) => {
                assert_eq!(
                    parsed.arena[*expr_id].kind,
                    ExprKind::Identifier("a.0".to_string())
                );
            }
            other => panic!("expected Return, got {other:?}"),
        }
    }

    #[test]
    fn rejects_duplicate_variable_declaration() {
        let src = "int main(void) { int a = 1; int a = 2; return a; }";
        let mut parsed = Parser::parse_program(src).unwrap();
        let err = Resolver::resolve_program(&mut parsed).unwrap_err();
        assert!(
            err.message
                .contains("duplicate declaration of variable 'a'")
        );
    }

    #[test]
    fn rejects_undeclared_variable() {
        let src = "int main(void) { return x; }";
        let mut parsed = Parser::parse_program(src).unwrap();
        let err = Resolver::resolve_program(&mut parsed).unwrap_err();
        assert!(err.message.contains("undeclared variable 'x'"));
    }

    #[test]
    fn rejects_non_lvalue_assignment() {
        let src = "int main(void) { 2 = 3; return 0; }";
        let mut parsed = Parser::parse_program(src).unwrap();
        let err = Resolver::resolve_program(&mut parsed).unwrap_err();
        assert!(err.message.contains("invalid lvalue"));
    }

    #[test]
    fn allows_self_initializing_declaration() {
        let src = "int main(void) { int a = a; return 0; }";
        let mut parsed = Parser::parse_program(src).unwrap();
        assert!(Resolver::resolve_program(&mut parsed).is_ok());
    }

    #[test]
    fn allows_forward_and_backward_goto_labels() {
        let src = "int main(void) { int a = 1; goto a; a: return a; }";
        let mut parsed = Parser::parse_program(src).unwrap();
        assert!(Resolver::resolve_program(&mut parsed).is_ok());
    }

    #[test]
    fn rejects_duplicate_label() {
        let src = "int main(void) { dup: return 1; dup: return 2; }";
        let mut parsed = Parser::parse_program(src).unwrap();
        let err = Resolver::resolve_program(&mut parsed).unwrap_err();
        assert!(err.message.contains("duplicate label 'dup'"));
    }

    #[test]
    fn rejects_goto_to_undeclared_label() {
        let src = "int main(void) { goto missing; return 0; }";
        let mut parsed = Parser::parse_program(src).unwrap();
        let err = Resolver::resolve_program(&mut parsed).unwrap_err();
        assert!(err.message.contains("undeclared label 'missing'"));
    }

    #[test]
    fn allows_shadowing_in_nested_compound_block() {
        let src = "int main(void) { int a = 1; { int a = 2; } return a; }";
        let mut parsed = Parser::parse_program(src).unwrap();
        Resolver::resolve_program(&mut parsed).unwrap();

        //outer 'a' is a.0, inner 'a' is a.1, return uses outer a.0
        match &parsed.program.function.body[2] {
            BlockItem::Statement(Statement::Return(expr_id)) => {
                assert_eq!(
                    parsed.arena[*expr_id].kind,
                    ExprKind::Identifier("a.0".to_string())
                );
            }
            other => panic!("expected Return, got {other:?}"),
        }
    }

    #[test]
    fn inner_block_variable_not_visible_outside() {
        let src = "int main(void) { { int a = 2; } return a; }";
        let mut parsed = Parser::parse_program(src).unwrap();
        let err = Resolver::resolve_program(&mut parsed).unwrap_err();
        assert!(err.message.contains("undeclared variable 'a'"));
    }
}
