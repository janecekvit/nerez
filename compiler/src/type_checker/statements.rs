//! Statements, and whether the code behind them can be reached.

use super::expressions::{apply_step, constant};
use super::{BodyChecker, Mutability, ResultType};
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::source::SourceRange;
use crate::syntax_tree::{self, Block, ExpressionKind, Name, TypeName, TypeNameKind};
use crate::typed_tree::{Branch, Expression, Statement, StatementKind, VariableIndex};
use crate::values::{ArithmeticOperator, Value, ValueType};

pub(super) struct CheckedBlock {
    pub statements: Vec<Statement>,
    /// Whether control can reach the end of the block.
    pub can_end: bool,
}

impl BodyChecker<'_, '_> {
    pub(super) fn check_block(&mut self, block: &Block) -> CheckedBlock {
        self.open_scope();
        let mut statements = Vec::new();
        let mut can_end = true;
        for (index, statement) in block.statements.iter().enumerate() {
            let (kind, can_continue) = self.check_statement(statement);
            can_end &= can_continue;
            let is_last = index + 1 == block.statements.len();
            let is_expression = matches!(statement.kind, syntax_tree::StatementKind::Expression(_));
            self.lacks_return_word |= is_last && is_expression && kind.is_none();
            statements.extend(kind.map(|kind| Statement {
                kind,
                range: statement.range,
            }));
        }

        self.close_scope();
        CheckedBlock {
            statements,
            can_end,
        }
    }

    /// The statement, unless it is refused, and whether control can go on behind it.
    fn check_statement(
        &mut self,
        statement: &syntax_tree::Statement,
    ) -> (Option<StatementKind>, bool) {
        let range = statement.range;
        match &statement.kind {
            syntax_tree::StatementKind::If {
                branches,
                otherwise,
            } => self.check_if(branches, otherwise.as_ref()),
            syntax_tree::StatementKind::While { condition, body } => {
                self.check_loop(None, Some(condition), None, body, range)
            }
            syntax_tree::StatementKind::For {
                initializer,
                condition,
                step,
                body,
            } => {
                self.open_scope();
                let checked = self.check_loop(
                    initializer.as_deref(),
                    condition.as_ref(),
                    step.as_deref(),
                    body,
                    range,
                );
                self.close_scope();
                checked
            }
            syntax_tree::StatementKind::Block(block) => {
                let block = self.check_block(block);
                (Some(StatementKind::Block(block.statements)), block.can_end)
            }
            syntax_tree::StatementKind::Break => {
                match self.loops.last_mut() {
                    Some(has_break) => *has_break = true,
                    None => self.report_outside_loop("break", range),
                }
                (Some(StatementKind::Break), false)
            }
            syntax_tree::StatementKind::Continue => {
                if self.loops.is_empty() {
                    self.report_outside_loop("continue", range);
                }
                (Some(StatementKind::Continue), false)
            }
            syntax_tree::StatementKind::Return(value) => {
                (self.check_return(value.as_ref(), range), false)
            }
            syntax_tree::StatementKind::Assert(condition) => {
                let condition = self.check_as(condition, ValueType::Bool);
                (condition.map(StatementKind::Assert), true)
            }
            syntax_tree::StatementKind::Declaration {
                is_mutable,
                type_name,
                name,
                value,
            } => (
                self.check_declaration(*is_mutable, type_name, name, value),
                true,
            ),
            syntax_tree::StatementKind::Assignment { target, value } => {
                (self.check_assignment(target, value), true)
            }
            syntax_tree::StatementKind::CompoundAssignment {
                target,
                operator,
                operator_range,
                value,
            } => {
                let checked = self.check_compound(target, *operator, *operator_range, value);
                (checked, true)
            }
            syntax_tree::StatementKind::Step {
                target,
                operator,
                range,
            } => (self.check_step(target, *operator, *range), true),
            syntax_tree::StatementKind::Expression(expression) => {
                (self.check_expression_statement(expression), true)
            }
        }
    }

    fn report_outside_loop(&mut self, word: &str, range: SourceRange) {
        self.report(
            DiagnosticCode::OutsideLoop,
            range,
            format!("`{word}` stands outside a loop"),
            "it belongs to the closest `while` or `for` around it",
        );
    }

    fn check_if(
        &mut self,
        branches: &[syntax_tree::Branch],
        otherwise: Option<&Block>,
    ) -> (Option<StatementKind>, bool) {
        let mut can_continue = false;
        let mut checked_branches = Vec::new();
        for branch in branches {
            let condition = self.check_as(&branch.condition, ValueType::Bool);
            let body = self.check_block(&branch.body);
            can_continue |= body.can_end;
            checked_branches.extend(condition.map(|condition| Branch {
                condition,
                body: body.statements,
            }));
        }
        let otherwise = match otherwise {
            Some(block) => {
                let block = self.check_block(block);
                can_continue |= block.can_end;
                block.statements
            }
            None => {
                can_continue = true;
                Vec::new()
            }
        };
        let kind = StatementKind::If {
            branches: checked_branches,
            otherwise,
        };
        (Some(kind), can_continue)
    }

    fn check_loop(
        &mut self,
        initializer: Option<&syntax_tree::Statement>,
        condition: Option<&syntax_tree::Expression>,
        step: Option<&syntax_tree::Statement>,
        body: &Block,
        range: SourceRange,
    ) -> (Option<StatementKind>, bool) {
        let initializer = initializer.and_then(|statement| self.check_part_of_loop(statement));
        let condition =
            condition.filter(|condition| !matches!(condition.kind, ExpressionKind::Boolean(true)));
        let is_endless = condition.is_none();
        let condition = condition.and_then(|condition| self.check_as(condition, ValueType::Bool));
        let step = step.and_then(|statement| self.check_part_of_loop(statement));
        self.loops.push(false);
        let body = self.check_block(body);
        let has_break = self.loops.pop().unwrap_or_default();
        let loop_kind = StatementKind::Loop {
            condition,
            body: body.statements,
            step: step.map(Box::new),
        };
        let kind = match initializer {
            Some(initializer) => StatementKind::Block(vec![
                initializer,
                Statement {
                    kind: loop_kind,
                    range,
                },
            ]),
            None => loop_kind,
        };
        (Some(kind), !is_endless || has_break)
    }

    fn check_part_of_loop(&mut self, statement: &syntax_tree::Statement) -> Option<Statement> {
        let (kind, _) = self.check_statement(statement);
        Some(Statement {
            kind: kind?,
            range: statement.range,
        })
    }

    fn check_return(
        &mut self,
        value: Option<&syntax_tree::Expression>,
        range: SourceRange,
    ) -> Option<StatementKind> {
        const REASON: &str = "`return` has a value exactly when the function has a result";
        match (self.result, value) {
            (ResultType::Value(value_type), Some(value)) => {
                let value = self.check_as(value, value_type)?;
                Some(StatementKind::Return(Some(value)))
            }
            (ResultType::Value(value_type), None) => {
                self.report(
                    DiagnosticCode::WrongReturn,
                    range,
                    format!("this `return` needs a value of type `{value_type}`"),
                    REASON,
                );
                None
            }
            (ResultType::Nothing, None) => Some(StatementKind::Return(None)),
            (ResultType::Nothing, Some(value)) => {
                self.check_any(value);
                self.report(
                    DiagnosticCode::WrongReturn,
                    value.range,
                    "there is no result to return",
                    REASON,
                );
                None
            }
            (ResultType::Invalid, value) => {
                if let Some(value) = value {
                    self.check_any(value);
                }
                None
            }
        }
    }

    fn check_declaration(
        &mut self,
        is_mutable: bool,
        type_name: &TypeName,
        name: &Name,
        value: &syntax_tree::Expression,
    ) -> Option<StatementKind> {
        let (value_type, value) = if type_name.kind == TypeNameKind::Auto {
            let value = self.check_value(value);
            (value.as_ref().map(|value| value.value_type), value)
        } else {
            let value_type = self.program.value_type(type_name, "a variable");
            let value = match value_type {
                Some(value_type) => self.check_as(value, value_type),
                None => {
                    self.check_any(value);
                    None
                }
            };
            (value_type, value)
        };
        let mutability = if is_mutable {
            Mutability::Mutable
        } else {
            Mutability::Immutable {
                type_range: type_name.range,
            }
        };
        let target = self.declare(name, value_type, mutability);
        Some(StatementKind::Assignment {
            target,
            value: value?,
        })
    }

    /// Finds a variable that is about to change.
    fn find_target(&mut self, target: &Name) -> Option<(VariableIndex, ValueType)> {
        let index = self.find_variable(&target.text, target.range)?;
        let variable = &mut self.variables[index.0];
        let value_type = variable.value_type;
        let name_range = variable.name_range;
        let is_reported = variable.is_change_reported;
        let mutability = variable.mutability;
        variable.is_change_reported = !matches!(mutability, Mutability::Mutable);
        if !is_reported {
            let name = &target.text;
            match mutability {
                Mutability::Mutable => {}
                Mutability::Immutable { type_range } => {
                    let start = SourceRange {
                        end: type_range.start,
                        ..type_range
                    };
                    self.program.diagnostics.push(
                        Diagnostic::new(
                            DiagnosticCode::ImmutableVariable,
                            target.range,
                            format!("`{name}` cannot be changed"),
                            "a variable keeps its first value unless it is declared `mut`",
                        )
                        .with_related(name_range, "it is declared here")
                        .with_edit(start, "mut "),
                    );
                }
                Mutability::Parameter => self.program.diagnostics.push(
                    Diagnostic::new(
                        DiagnosticCode::ImmutableVariable,
                        target.range,
                        format!("the parameter `{name}` cannot be changed"),
                        "a parameter is only read; copy it to a `mut` variable",
                    )
                    .with_related(name_range, "it is declared here"),
                ),
            }
        }
        Some((index, value_type?))
    }

    fn check_assignment(
        &mut self,
        target: &Name,
        value: &syntax_tree::Expression,
    ) -> Option<StatementKind> {
        match self.find_target(target) {
            Some((target, value_type)) => Some(StatementKind::Assignment {
                target,
                value: self.check_as(value, value_type)?,
            }),
            None => {
                self.check_any(value);
                None
            }
        }
    }

    fn check_compound(
        &mut self,
        target: &Name,
        operator: ArithmeticOperator,
        operator_range: SourceRange,
        value: &syntax_tree::Expression,
    ) -> Option<StatementKind> {
        let Some((variable, value_type)) = self.find_target(target) else {
            self.check_any(value);
            return None;
        };
        let first = Self::read_variable(variable, value_type, target.range);
        let operand = self.check_value(value)?;
        let result = self.add_step(first, None, operator, operator_range, operand, value)?;
        self.assign_arithmetic(target, variable, value_type, operator, result)
    }

    fn check_step(
        &mut self,
        target: &Name,
        operator: ArithmeticOperator,
        range: SourceRange,
    ) -> Option<StatementKind> {
        let (variable, value_type) = self.find_target(target)?;
        let one = match value_type {
            ValueType::Bool => {
                self.report(
                    DiagnosticCode::WrongOperandType,
                    range,
                    format!("`{operator}{operator}` does not work on `bool`"),
                    "only a number can go one up or down",
                );
                return None;
            }
            ValueType::Int | ValueType::Byte => Value::Int(1),
            ValueType::Float => Value::Float(1.0),
        };
        let first = Self::read_variable(variable, value_type, target.range);
        let result = apply_step(first, operator, constant(one, range), range);
        self.assign_arithmetic(target, variable, value_type, operator, result)
    }

    /// Arithmetic on a `byte` gives an `int`, which does not fit back without a conversion.
    fn assign_arithmetic(
        &mut self,
        target: &Name,
        variable: VariableIndex,
        value_type: ValueType,
        operator: ArithmeticOperator,
        value: Expression,
    ) -> Option<StatementKind> {
        if value.value_type != value_type {
            let name = &target.text;
            self.report(
                DiagnosticCode::TypeMismatch,
                value.range,
                format!(
                    "the result is `{}`, but `{name}` is `{value_type}`",
                    value.value_type
                ),
                format!(
                    "arithmetic on a `byte` gives an `int`; write `{name} = byte({name} {operator} \
                     ...)`"
                ),
            );
            return None;
        }
        Some(StatementKind::Assignment {
            target: variable,
            value,
        })
    }

    fn check_expression_statement(
        &mut self,
        expression: &syntax_tree::Expression,
    ) -> Option<StatementKind> {
        let result = if let ExpressionKind::Call {
            function,
            arguments,
        } = &expression.kind
        {
            let (call, result) = self.check_call(function, arguments, expression.range);
            match result {
                ResultType::Nothing => return call.map(StatementKind::Call),
                ResultType::Invalid => return None,
                ResultType::Value(value_type) => value_type,
            }
        } else {
            self.check_value(expression)?.value_type
        };
        self.report(
            DiagnosticCode::UnusedResult,
            expression.range,
            format!("this value of type `{result}` is not used"),
            "a result that nobody uses is a mistake; store it, or remove the statement",
        );
        None
    }
}
