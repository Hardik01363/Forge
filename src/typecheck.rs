use crate::ast::{
    AstArena, BlockItem, Declaration, ExprId, ExprKind, ForInit, FunctionDeclaration, Statement,
};
use crate::parser::ParsedProgram;
use crate::resolve::SemanticError;
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Int,
    FunType { param_count: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Symbol {
    pub ty: Type,
    pub defined: bool,
}

pub type SymbolTable = HashMap<String, Symbol>;

pub struct Typechecker<'a> {
    arena: &'a AstArena,
    symbols: SymbolTable,
}

impl<'a> Typechecker<'a> {
    pub fn check_program(parsed: &'a ParsedProgram) -> Result<SymbolTable, SemanticError> {
        let mut checker = Self {
            arena: &parsed.arena,
            symbols: HashMap::new(),
        };

        for func in &parsed.program.functions {
            checker.check_function(func)?;
        }

        Ok(checker.symbols)
    }

    fn register_function(&mut self, func: &FunctionDeclaration) -> Result<(), SemanticError> {
        let fun_type = Type::FunType {
            param_count: func.params.len(),
        };
        let has_body = func.body.is_some();

        let mut already_defined = false;
        if let Some(existing) = self.symbols.get(&func.name) {
            if existing.ty != fun_type {
                return Err(SemanticError {
                    message: format!("incompatible declarations for '{}'", func.name),
                    span: func.span,
                });
            }
            already_defined = existing.defined;
            if already_defined && has_body {
                return Err(SemanticError {
                    message: format!("redefinition of function '{}'", func.name),
                    span: func.span,
                });
            }
        }

        self.symbols.insert(
            func.name.clone(),
            Symbol {
                ty: fun_type,
                defined: already_defined || has_body,
            },
        );
        Ok(())
    }

    fn check_function(&mut self, func: &FunctionDeclaration) -> Result<(), SemanticError> {
        self.register_function(func)?;

        if let Some(body) = &func.body {
            for param in &func.params {
                self.symbols.insert(
                    param.clone(),
                    Symbol {
                        ty: Type::Int,
                        defined: true,
                    },
                );
            }
            for item in body {
                self.check_block_item(item)?;
            }
        }
        Ok(())
    }

    fn check_block_item(&mut self, item: &BlockItem) -> Result<(), SemanticError> {
        match item {
            BlockItem::Declaration(decl) => self.check_declaration(decl),
            BlockItem::FunDecl(fdecl) => self.register_function(fdecl),
            BlockItem::Statement(stmt) => self.check_statement(stmt),
        }
    }

    fn check_declaration(&mut self, decl: &Declaration) -> Result<(), SemanticError> {
        self.symbols.insert(
            decl.name.clone(),
            Symbol {
                ty: Type::Int,
                defined: true,
            },
        );
        if let Some(init_id) = decl.init {
            self.check_expr(init_id)?;
        }
        Ok(())
    }

    fn check_statement(&mut self, stmt: &Statement) -> Result<(), SemanticError> {
        match stmt {
            Statement::Return(e) | Statement::Expression(e) => {
                self.check_expr(*e)?;
                Ok(())
            }
            Statement::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.check_expr(*condition)?;
                self.check_statement(then_branch)?;
                if let Some(e) = else_branch {
                    self.check_statement(e)?;
                }
                Ok(())
            }
            Statement::Compound(items) => {
                for item in items {
                    self.check_block_item(item)?;
                }
                Ok(())
            }
            Statement::While {
                condition, body, ..
            } => {
                self.check_expr(*condition)?;
                self.check_statement(body)
            }
            Statement::DoWhile {
                body, condition, ..
            } => {
                self.check_statement(body)?;
                self.check_expr(*condition)?;
                Ok(())
            }
            Statement::For {
                init,
                condition,
                post,
                body,
                ..
            } => {
                match init {
                    ForInit::Declaration(decl) => self.check_declaration(decl)?,
                    ForInit::Expression(Some(e)) => {
                        self.check_expr(*e)?;
                    }
                    ForInit::Expression(None) => {}
                }
                if let Some(c) = condition {
                    self.check_expr(*c)?;
                }
                if let Some(p) = post {
                    self.check_expr(*p)?;
                }
                self.check_statement(body)
            }
            Statement::Switch { expr, body, .. } => {
                self.check_expr(*expr)?;
                self.check_statement(body)
            }
            Statement::Case { statement, .. }
            | Statement::Default { statement, .. }
            | Statement::Labeled { statement, .. } => self.check_statement(statement),
            Statement::Break(_) | Statement::Continue(_) | Statement::Goto(_) | Statement::Null => {
                Ok(())
            }
        }
    }

    fn check_expr(&self, expr_id: ExprId) -> Result<Type, SemanticError> {
        let node = &self.arena[expr_id];
        match &node.kind {
            ExprKind::Integer(_) | ExprKind::Float(_) => Ok(Type::Int),
            ExprKind::Identifier(name) => {
                let sym = self.symbols.get(name).ok_or_else(|| SemanticError {
                    message: format!("undeclared identifier '{name}'"),
                    span: node.span,
                })?;
                if matches!(sym.ty, Type::FunType { .. }) {
                    return Err(SemanticError {
                        message: format!("function '{name}' used as a variable"),
                        span: node.span,
                    });
                }
                Ok(sym.ty.clone())
            }
            ExprKind::Grouping(inner) => self.check_expr(*inner),
            ExprKind::Unary { operand, .. }
            | ExprKind::PrefixIncr { operand, .. }
            | ExprKind::PostfixIncr { operand, .. } => self.check_expr(*operand),
            ExprKind::Binary { left, right, .. }
            | ExprKind::Assignment { left, right }
            | ExprKind::CompoundAssignment { left, right, .. } => {
                self.check_expr(*left)?;
                self.check_expr(*right)
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                self.check_expr(*condition)?;
                self.check_expr(*then_expr)?;
                self.check_expr(*else_expr)
            }
            ExprKind::FunctionCall { name, args } => {
                let sym = self.symbols.get(name).ok_or_else(|| SemanticError {
                    message: format!("undeclared function '{name}'"),
                    span: node.span,
                })?;
                match sym.ty {
                    Type::Int => Err(SemanticError {
                        message: format!("variable '{name}' called as a function"),
                        span: node.span,
                    }),
                    Type::FunType { param_count } => {
                        if args.len() != param_count {
                            return Err(SemanticError {
                                message: format!(
                                    "function '{name}' expects {param_count} arguments, got {}",
                                    args.len()
                                ),
                                span: node.span,
                            });
                        }
                        for arg in args {
                            self.check_expr(*arg)?;
                        }
                        Ok(Type::Int)
                    }
                }
            }
        }
    }
}
