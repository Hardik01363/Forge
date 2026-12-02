use crate::ast::{AstArena, BlockItem, Declaration, ExprId, ExprKind, Statement};
use crate::lexer::Span;
use crate::parser::ParsedProgram;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticError {
    pub message: String,
    pub span: Span,
}

pub struct Resolver<'a> {
    arena: &'a mut AstArena,
    variable_map: HashMap<String, String>,
    counter: usize,
}

impl<'a> Resolver<'a> {
    pub fn new(arena: &'a mut AstArena) -> Self {
        Self {
            arena,
            variable_map: HashMap::new(),
            counter: 0,
        }
    }

    //generates a unique internal name for a declared variable (e.g., "x.0").
    fn make_unique_name(&mut self, name: &str) -> String {
        let unique = format!("{name}.{}", self.counter);
        self.counter += 1;
        unique
    }

    //resolves all variables and validates semantics across a parsed program.
    pub fn resolve_program(parsed: &mut ParsedProgram) -> Result<(), SemanticError> {
        let mut resolver = Resolver::new(&mut parsed.arena);
        for item in &mut parsed.program.function.body {
            resolver.resolve_block_item(item)?;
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
        if self.variable_map.contains_key(&decl.name) {
            return Err(SemanticError {
                message: format!("duplicate declaration of variable '{}'", decl.name),
                span: decl.span,
            });
        }

        let unique_name = self.make_unique_name(&decl.name);
        self.variable_map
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
            Statement::Null => Ok(()),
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
                if let Some(unique_name) = self.variable_map.get(&name) {
                    self.arena[expr_id].kind = ExprKind::Identifier(unique_name.clone());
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
}
