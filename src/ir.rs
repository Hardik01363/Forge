use crate::ast::{
    AstArena, BinaryOp, BlockItem, Declaration, ExprId, ExprKind, ForInit, IncrOp, Program,
    Statement, UnaryOp,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Val {
    Constant(i64),
    Var(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrUnaryOp {
    Negate,
    Complement,
    Not,
}

impl From<UnaryOp> for IrUnaryOp {
    fn from(op: UnaryOp) -> Self {
        match op {
            UnaryOp::Negate => IrUnaryOp::Negate,
            UnaryOp::Complement => IrUnaryOp::Complement,
            UnaryOp::Not => IrUnaryOp::Not,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrBinaryOp {
    Add,
    Subtract,
    Multiply,
    Divide,
    Modulo,
    BitwiseAnd,
    BitwiseOr,
    BitwiseXor,
    ShiftLeft,
    ShiftRight,
    Equal,
    NotEqual,
    LessThan,
    LessOrEqual,
    GreaterThan,
    GreaterOrEqual,
}

impl From<BinaryOp> for IrBinaryOp {
    fn from(op: BinaryOp) -> Self {
        match op {
            BinaryOp::Add => IrBinaryOp::Add,
            BinaryOp::Subtract => IrBinaryOp::Subtract,
            BinaryOp::Multiply => IrBinaryOp::Multiply,
            BinaryOp::Divide => IrBinaryOp::Divide,
            BinaryOp::Modulo => IrBinaryOp::Modulo,
            BinaryOp::BitwiseAnd => IrBinaryOp::BitwiseAnd,
            BinaryOp::BitwiseOr => IrBinaryOp::BitwiseOr,
            BinaryOp::BitwiseXor => IrBinaryOp::BitwiseXor,
            BinaryOp::ShiftLeft => IrBinaryOp::ShiftLeft,
            BinaryOp::ShiftRight => IrBinaryOp::ShiftRight,
            BinaryOp::Equal => IrBinaryOp::Equal,
            BinaryOp::NotEqual => IrBinaryOp::NotEqual,
            BinaryOp::LessThan => IrBinaryOp::LessThan,
            BinaryOp::LessOrEqual => IrBinaryOp::LessOrEqual,
            BinaryOp::GreaterThan => IrBinaryOp::GreaterThan,
            BinaryOp::GreaterOrEqual => IrBinaryOp::GreaterOrEqual,
            BinaryOp::LogicalAnd | BinaryOp::LogicalOr => {
                panic!(
                    "LogicalAnd and LogicalOr should be lowered with control flow, not as IrBinaryOp"
                )
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Instruction {
    Return(Val),
    Unary {
        op: IrUnaryOp,
        src: Val,
        dst: Val,
    },
    Binary {
        op: IrBinaryOp,
        left: Val,
        right: Val,
        dst: Val,
    },
    Copy {
        src: Val,
        dst: Val,
    },
    Label(String),
    Jump(String),
    JumpIfZero {
        condition: Val,
        target: String,
    },
    JumpIfNotZero {
        condition: Val,
        target: String,
    },
    FunCall {
        name: String,
        args: Vec<Val>,
        dst: Val,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrFunction {
    pub name: String,
    pub params: Vec<String>,
    pub instructions: Vec<Instruction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrProgram {
    pub functions: Vec<IrFunction>,
}

pub struct IrLowerer<'a> {
    arena: &'a AstArena,
    instructions: Vec<Instruction>,
    var_counter: usize,
    label_counter: usize,
}

impl<'a> IrLowerer<'a> {
    pub fn new(arena: &'a AstArena) -> Self {
        Self {
            arena,
            instructions: Vec::new(),
            var_counter: 0,
            label_counter: 0,
        }
    }

    //generates a fresh, unique temporary variable name.
    fn make_temporary(&mut self) -> Val {
        let name = format!("tmp.{}", self.var_counter);
        self.var_counter += 1;
        Val::Var(name)
    }

    //generates a fresh, unique temporary label name.
    fn make_label(&mut self, prefix: &str) -> String {
        let label = format!(".L{}.{}", prefix, self.label_counter);
        self.label_counter += 1;
        label
    }

    fn extract_lvalue_name(&self, mut expr_id: ExprId) -> String {
        loop {
            match &self.arena[expr_id].kind {
                ExprKind::Identifier(name) => return name.clone(),
                ExprKind::Grouping(inner) => expr_id = *inner,
                other => unreachable!("invalid lvalue survived semantic analysis: {other:?}"),
            }
        }
    }

    //lowers an AST expression into a sequence of TAC instructions,
    //returning the `Val` (constant or temporary) that holds the final result.
    pub fn lower_expr(&mut self, expr_id: ExprId) -> Val {
        let node = &self.arena[expr_id];
        match &node.kind {
            ExprKind::Integer(val) => Val::Constant(*val as i64),
            ExprKind::Identifier(name) => Val::Var(name.clone()),
            ExprKind::Grouping(inner) => self.lower_expr(*inner),
            ExprKind::Unary { op, operand } => {
                let src = self.lower_expr(*operand);
                let dst = self.make_temporary();
                self.instructions.push(Instruction::Unary {
                    op: IrUnaryOp::from(*op),
                    src,
                    dst: dst.clone(),
                });
                dst
            }
            ExprKind::Binary { op, left, right } => {
                match op {
                    BinaryOp::LogicalAnd => {
                        //short-circuit steps for AND:
                        //evaluate left
                        //if left == 0, jump to false_label
                        //evaluate right
                        //if right == 0, jump to false_label
                        //dst = 1; jump to end_label
                        //false_label:
                        //dst = 0
                        //end_label:
                        let dst = self.make_temporary();
                        let false_label = self.make_label("and_false");
                        let end_label = self.make_label("and_end");

                        let left_val = self.lower_expr(*left);
                        self.instructions.push(Instruction::JumpIfZero {
                            condition: left_val,
                            target: false_label.clone(),
                        });

                        let right_val = self.lower_expr(*right);
                        self.instructions.push(Instruction::JumpIfZero {
                            condition: right_val,
                            target: false_label.clone(),
                        });

                        self.instructions.push(Instruction::Copy {
                            src: Val::Constant(1),
                            dst: dst.clone(),
                        });
                        self.instructions.push(Instruction::Jump(end_label.clone()));

                        self.instructions.push(Instruction::Label(false_label));
                        self.instructions.push(Instruction::Copy {
                            src: Val::Constant(0),
                            dst: dst.clone(),
                        });

                        self.instructions.push(Instruction::Label(end_label));
                        dst
                    }
                    BinaryOp::LogicalOr => {
                        //short-circuit steps for OR:
                        //evaluate left
                        //if left != 0, jump to true_label
                        //evaluate right
                        //if right != 0, jump to true_label
                        //dst = 0; jump to end_label
                        //true_label:
                        //dst = 1
                        //end_label:
                        let dst = self.make_temporary();
                        let true_label = self.make_label("or_true");
                        let end_label = self.make_label("or_end");

                        let left_val = self.lower_expr(*left);
                        self.instructions.push(Instruction::JumpIfNotZero {
                            condition: left_val,
                            target: true_label.clone(),
                        });

                        let right_val = self.lower_expr(*right);
                        self.instructions.push(Instruction::JumpIfNotZero {
                            condition: right_val,
                            target: true_label.clone(),
                        });

                        self.instructions.push(Instruction::Copy {
                            src: Val::Constant(0),
                            dst: dst.clone(),
                        });
                        self.instructions.push(Instruction::Jump(end_label.clone()));

                        self.instructions.push(Instruction::Label(true_label));
                        self.instructions.push(Instruction::Copy {
                            src: Val::Constant(1),
                            dst: dst.clone(),
                        });

                        self.instructions.push(Instruction::Label(end_label));
                        dst
                    }
                    _ => {
                        let left_val = self.lower_expr(*left);
                        let right_val = self.lower_expr(*right);
                        let dst = self.make_temporary();
                        self.instructions.push(Instruction::Binary {
                            op: IrBinaryOp::from(*op),
                            left: left_val,
                            right: right_val,
                            dst: dst.clone(),
                        });
                        dst
                    }
                }
            }
            ExprKind::Assignment { left, right } => {
                let target_name = self.extract_lvalue_name(*left);
                let rhs_val = self.lower_expr(*right);
                let dst = Val::Var(target_name);
                self.instructions.push(Instruction::Copy {
                    src: rhs_val,
                    dst: dst.clone(),
                });
                dst
            }
            ExprKind::Conditional {
                condition,
                then_expr,
                else_expr,
            } => {
                let dst = self.make_temporary();
                let else_label = self.make_label("cond_else");
                let end_label = self.make_label("cond_end");

                let cond_val = self.lower_expr(*condition);
                self.instructions.push(Instruction::JumpIfZero {
                    condition: cond_val,
                    target: else_label.clone(),
                });

                let then_val = self.lower_expr(*then_expr);
                self.instructions.push(Instruction::Copy {
                    src: then_val,
                    dst: dst.clone(),
                });
                self.instructions.push(Instruction::Jump(end_label.clone()));

                self.instructions.push(Instruction::Label(else_label));
                let else_val = self.lower_expr(*else_expr);
                self.instructions.push(Instruction::Copy {
                    src: else_val,
                    dst: dst.clone(),
                });

                self.instructions.push(Instruction::Label(end_label));
                dst
            }
            ExprKind::CompoundAssignment { op, left, right } => {
                let target_name = self.extract_lvalue_name(*left);
                let rhs_val = self.lower_expr(*right);
                let dst = Val::Var(target_name);
                self.instructions.push(Instruction::Binary {
                    op: IrBinaryOp::from(*op),
                    left: dst.clone(),
                    right: rhs_val,
                    dst: dst.clone(),
                });
                dst
            }
            ExprKind::PrefixIncr { op, operand } => {
                let target = Val::Var(self.extract_lvalue_name(*operand));
                let bin_op = match op {
                    IncrOp::Increment => IrBinaryOp::Add,
                    IncrOp::Decrement => IrBinaryOp::Subtract,
                };
                self.instructions.push(Instruction::Binary {
                    op: bin_op,
                    left: target.clone(),
                    right: Val::Constant(1),
                    dst: target.clone(),
                });
                target
            }
            ExprKind::PostfixIncr { op, operand } => {
                let target = Val::Var(self.extract_lvalue_name(*operand));
                let old_val = self.make_temporary();
                self.instructions.push(Instruction::Copy {
                    src: target.clone(),
                    dst: old_val.clone(),
                });
                let bin_op = match op {
                    IncrOp::Increment => IrBinaryOp::Add,
                    IncrOp::Decrement => IrBinaryOp::Subtract,
                };
                self.instructions.push(Instruction::Binary {
                    op: bin_op,
                    left: target.clone(),
                    right: Val::Constant(1),
                    dst: target,
                });
                old_val
            }
            ExprKind::FunctionCall { name, args } => {
                let arg_vals: Vec<Val> = args.iter().map(|&arg| self.lower_expr(arg)).collect();
                let dst = self.make_temporary();
                self.instructions.push(Instruction::FunCall {
                    name: name.clone(),
                    args: arg_vals,
                    dst: dst.clone(),
                });
                dst
            }
            ExprKind::Float(_) => todo!("will implement floating point lowering later :D"),
        }
    }

    fn lower_block_item(&mut self, item: &BlockItem) {
        match item {
            BlockItem::Declaration(decl) => self.lower_declaration(decl),
            BlockItem::Statement(stmt) => self.lower_statement(stmt),
            BlockItem::FunDecl(_) => {}
        }
    }

    fn lower_declaration(&mut self, decl: &Declaration) {
        if let Some(init_id) = decl.init {
            let init_val = self.lower_expr(init_id);
            self.instructions.push(Instruction::Copy {
                src: init_val,
                dst: Val::Var(decl.name.clone()),
            });
        }
    }

    fn lower_statement(&mut self, stmt: &Statement) {
        match stmt {
            Statement::Return(expr_id) => {
                let result_val = self.lower_expr(*expr_id);
                self.instructions.push(Instruction::Return(result_val));
            }
            Statement::Expression(expr_id) => {
                self.lower_expr(*expr_id);
            }
            Statement::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let cond_val = self.lower_expr(*condition);
                if let Some(else_stmt) = else_branch {
                    let else_label = self.make_label("if_else");
                    let end_label = self.make_label("if_end");

                    self.instructions.push(Instruction::JumpIfZero {
                        condition: cond_val,
                        target: else_label.clone(),
                    });
                    self.lower_statement(then_branch);
                    self.instructions.push(Instruction::Jump(end_label.clone()));

                    self.instructions.push(Instruction::Label(else_label));
                    self.lower_statement(else_stmt);
                    self.instructions.push(Instruction::Label(end_label));
                } else {
                    let end_label = self.make_label("if_end");
                    self.instructions.push(Instruction::JumpIfZero {
                        condition: cond_val,
                        target: end_label.clone(),
                    });
                    self.lower_statement(then_branch);
                    self.instructions.push(Instruction::Label(end_label));
                }
            }
            Statement::Goto(target) => {
                self.instructions.push(Instruction::Jump(target.clone()));
            }
            Statement::Labeled { label, statement } => {
                self.instructions.push(Instruction::Label(label.clone()));
                self.lower_statement(statement);
            }
            Statement::Null => {}
            Statement::Compound(items) => {
                for item in items {
                    self.lower_block_item(item);
                }
            }
            Statement::Break(target) | Statement::Continue(target) => {
                let lbl = target.clone().expect("resolved break/continue target");
                self.instructions.push(Instruction::Jump(lbl));
            }
            Statement::While {
                condition,
                body,
                break_label,
                continue_label,
            } => {
                let cont_lbl = continue_label.clone().expect("resolved while continue");
                let brk_lbl = break_label.clone().expect("resolved while break");

                self.instructions.push(Instruction::Label(cont_lbl.clone()));
                let cond_val = self.lower_expr(*condition);
                self.instructions.push(Instruction::JumpIfZero {
                    condition: cond_val,
                    target: brk_lbl.clone(),
                });
                self.lower_statement(body);
                self.instructions.push(Instruction::Jump(cont_lbl));
                self.instructions.push(Instruction::Label(brk_lbl));
            }
            Statement::DoWhile {
                body,
                condition,
                break_label,
                continue_label,
            } => {
                let start_lbl = self.make_label("do_start");
                let cont_lbl = continue_label.clone().expect("resolved do continue");
                let brk_lbl = break_label.clone().expect("resolved do break");

                self.instructions
                    .push(Instruction::Label(start_lbl.clone()));
                self.lower_statement(body);
                self.instructions.push(Instruction::Label(cont_lbl));
                let cond_val = self.lower_expr(*condition);
                self.instructions.push(Instruction::JumpIfNotZero {
                    condition: cond_val,
                    target: start_lbl,
                });
                self.instructions.push(Instruction::Label(brk_lbl));
            }
            Statement::For {
                init,
                condition,
                post,
                body,
                break_label,
                continue_label,
            } => {
                let start_lbl = self.make_label("for_start");
                let cont_lbl = continue_label.clone().expect("resolved for continue");
                let brk_lbl = break_label.clone().expect("resolved for break");

                match init {
                    ForInit::Declaration(decl) => self.lower_declaration(decl),
                    ForInit::Expression(Some(expr_id)) => {
                        self.lower_expr(*expr_id);
                    }
                    ForInit::Expression(None) => {}
                }

                self.instructions
                    .push(Instruction::Label(start_lbl.clone()));
                if let Some(cond_id) = condition {
                    let cond_val = self.lower_expr(*cond_id);
                    self.instructions.push(Instruction::JumpIfZero {
                        condition: cond_val,
                        target: brk_lbl.clone(),
                    });
                }
                self.lower_statement(body);
                self.instructions.push(Instruction::Label(cont_lbl));
                if let Some(post_id) = post {
                    self.lower_expr(*post_id);
                }
                self.instructions.push(Instruction::Jump(start_lbl));
                self.instructions.push(Instruction::Label(brk_lbl));
            }
            Statement::Switch {
                expr,
                body,
                cases,
                default_label,
                break_label,
            } => {
                let switch_val = self.lower_expr(*expr);
                let brk_lbl = break_label.clone().expect("resolved switch break");

                for (case_val, case_lbl) in cases {
                    let cmp_dst = self.make_temporary();
                    self.instructions.push(Instruction::Binary {
                        op: IrBinaryOp::Equal,
                        left: switch_val.clone(),
                        right: Val::Constant(*case_val),
                        dst: cmp_dst.clone(),
                    });
                    self.instructions.push(Instruction::JumpIfNotZero {
                        condition: cmp_dst,
                        target: case_lbl.clone(),
                    });
                }

                let fallback = default_label.clone().unwrap_or_else(|| brk_lbl.clone());
                self.instructions.push(Instruction::Jump(fallback));
                self.lower_statement(body);
                self.instructions.push(Instruction::Label(brk_lbl));
            }
            Statement::Case {
                label, statement, ..
            }
            | Statement::Default { label, statement } => {
                let lbl = label.clone().expect("resolved case/default label");
                self.instructions.push(Instruction::Label(lbl));
                self.lower_statement(statement);
            }
        }
    }

    //lowers an AST program into an `IrProgram`.
    pub fn lower_program(arena: &AstArena, program: &Program) -> IrProgram {
        let mut functions = Vec::new();
        let mut lowerer = IrLowerer::new(arena);

        for func in &program.functions {
            let Some(body) = &func.body else {
                continue; //forward declaration only
            };

            for item in body {
                lowerer.lower_block_item(item);
            }

            if !matches!(lowerer.instructions.last(), Some(Instruction::Return(_))) {
                lowerer
                    .instructions
                    .push(Instruction::Return(Val::Constant(0)));
            }

            functions.push(IrFunction {
                name: func.name.clone(),
                params: func.params.clone(),
                instructions: std::mem::take(&mut lowerer.instructions),
            });
        }
        IrProgram { functions }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::Parser;

    #[test]
    fn lowers_simple_return_constant() {
        let src = "int main(void) { return 42; }";
        let parsed = Parser::parse_program(src).unwrap();
        let ir = IrLowerer::lower_program(&parsed.arena, &parsed.program);

        assert_eq!(ir.functions.len(), 1);
        let f = &ir.functions[0];
        assert_eq!(f.name, "main");
        assert_eq!(f.instructions, vec![Instruction::Return(Val::Constant(42))]);
    }

    #[test]
    fn lowers_complex_nested_expression_into_three_address_code() {
        //return 1 + 2 * 3;
        //In TAC, this must linearize into the below 3 instructions:
        //tmp.0 = 2 * 3
        //tmp.1 = 1 + tmp.0
        //return tmp.1
        let src = "int main(void) { return 1 + 2 * 3; }";
        let parsed = Parser::parse_program(src).unwrap();
        let ir = IrLowerer::lower_program(&parsed.arena, &parsed.program);

        let f = &ir.functions[0];
        assert_eq!(
            f.instructions,
            vec![
                Instruction::Binary {
                    op: IrBinaryOp::Multiply,
                    left: Val::Constant(2),
                    right: Val::Constant(3),
                    dst: Val::Var("tmp.0".to_string()),
                },
                Instruction::Binary {
                    op: IrBinaryOp::Add,
                    left: Val::Constant(1),
                    right: Val::Var("tmp.0".to_string()),
                    dst: Val::Var("tmp.1".to_string()),
                },
                Instruction::Return(Val::Var("tmp.1".to_string())),
            ]
        );
    }

    #[test]
    fn lowers_logical_and_with_short_circuit_labels() {
        let src = "int main(void) { return 1 && 2; }";
        let parsed = Parser::parse_program(src).unwrap();
        let ir = IrLowerer::lower_program(&parsed.arena, &parsed.program);

        let has_jump_if_zero = ir.functions[0]
            .instructions
            .iter()
            .any(|i| matches!(i, Instruction::JumpIfZero { .. }));
        let has_label = ir.functions[0]
            .instructions
            .iter()
            .any(|i| matches!(i, Instruction::Label(_)));
        assert!(has_jump_if_zero);
        assert!(has_label);
    }

    #[test]
    fn lowers_relational_operators_in_ir() {
        let src = "int main(void) { return 3 <= 5; }";
        let parsed = Parser::parse_program(src).unwrap();
        let ir = IrLowerer::lower_program(&parsed.arena, &parsed.program);

        let has_relational = ir.functions[0].instructions.iter().any(|i| {
            matches!(
                i,
                Instruction::Binary {
                    op: IrBinaryOp::LessOrEqual,
                    ..
                }
            )
        });
        assert!(has_relational);
    }

    #[test]
    fn lowers_variable_declaration_and_assignment() {
        let src = "int main(void) { int a = 2; a = a + 3; return a; }";
        let mut parsed = Parser::parse_program(src).unwrap();
        crate::resolve::Resolver::resolve_program(&mut parsed).unwrap();
        let ir = IrLowerer::lower_program(&parsed.arena, &parsed.program);

        assert_eq!(
            ir.functions[0].instructions,
            vec![
                Instruction::Copy {
                    src: Val::Constant(2),
                    dst: Val::Var("a.0".to_string()),
                },
                Instruction::Binary {
                    op: IrBinaryOp::Add,
                    left: Val::Var("a.0".to_string()),
                    right: Val::Constant(3),
                    dst: Val::Var("tmp.0".to_string()),
                },
                Instruction::Copy {
                    src: Val::Var("tmp.0".to_string()),
                    dst: Val::Var("a.0".to_string()),
                },
                Instruction::Return(Val::Var("a.0".to_string())),
            ]
        );
    }
}
