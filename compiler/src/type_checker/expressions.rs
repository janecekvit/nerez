//! Expressions and conversions between types.

use super::{BodyChecker, ResultType};
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::parser::cpp_type;
use crate::source::SourceRange;
use crate::syntax_tree::{self, ExpressionKind as SyntaxKind, Name};
use crate::typed_tree::{
    ArithmeticStep, Call, Expression, ExpressionKind, FunctionIndex, VariableIndex,
};
use crate::values::{ArithmeticOperator, ComparisonOperator, Value, ValueType};

const NO_IMPLICIT_CONVERSION: &str = "only a `byte` becomes an `int` by itself; other conversions \
     are written as `int(x)`, `byte(x)` or `float(x)`";

impl BodyChecker<'_, '_> {
    /// Checks an expression whose value is of no interest any more.
    pub(super) fn check_any(&mut self, expression: &syntax_tree::Expression) {
        if let SyntaxKind::Call {
            function,
            arguments,
        } = &expression.kind
        {
            self.check_call(function, arguments, expression.range);
        } else {
            self.check_value(expression);
        }
    }

    /// Checks an expression whose value has to become the expected type.
    pub(super) fn check_as(
        &mut self,
        expression: &syntax_tree::Expression,
        expected: ValueType,
    ) -> Option<Expression> {
        if let (SyntaxKind::Integer(value), ValueType::Byte) = (&expression.kind, expected) {
            return self.check_byte_literal(*value, expression.range);
        }
        let value = self.check_value(expression)?;
        let found = value.value_type;
        if found == expected {
            return Some(value);
        }
        if (found, expected) == (ValueType::Byte, ValueType::Int) {
            return Some(widen(value));
        }
        let reason = if expected == ValueType::Bool {
            "a number is not a condition; compare it, for example with `!= 0`"
        } else {
            NO_IMPLICIT_CONVERSION
        };
        let mut diagnostic = Diagnostic::new(
            DiagnosticCode::TypeMismatch,
            expression.range,
            format!("expected `{expected}`, found `{found}`"),
            reason,
        );
        if expected == ValueType::Float
            && let Some(literal) = self.as_float_literal(expression)
        {
            diagnostic = diagnostic.with_edit(expression.range, literal);
        }
        self.program.diagnostics.push(diagnostic);
        None
    }

    fn check_byte_literal(&mut self, value: i64, range: SourceRange) -> Option<Expression> {
        match u8::try_from(value) {
            Ok(value) => Some(constant(Value::Byte(value), range)),
            Err(_) => {
                self.report(
                    DiagnosticCode::LiteralDoesNotFit,
                    range,
                    format!("{value} does not fit into a `byte`"),
                    "a `byte` holds the numbers 0 to 255",
                );
                None
            }
        }
    }

    /// A decimal integer literal written as a `float`.
    fn as_float_literal(&self, expression: &syntax_tree::Expression) -> Option<String> {
        let text = self.program.sources.text(expression.range);
        let digits = text.strip_prefix('-').unwrap_or(text).trim_start();
        let is_decimal = matches!(expression.kind, SyntaxKind::Integer(_))
            && digits
                .chars()
                .all(|character| character.is_ascii_digit() || character == '\'');
        is_decimal.then(|| format!("{text}.0"))
    }

    /// Checks an expression that has to have a value.
    pub(super) fn check_value(
        &mut self,
        expression: &syntax_tree::Expression,
    ) -> Option<Expression> {
        let range = expression.range;
        match &expression.kind {
            SyntaxKind::Invalid => None,
            SyntaxKind::Integer(value) => Some(constant(Value::Int(*value), range)),
            SyntaxKind::Float(value) => Some(constant(Value::Float(*value), range)),
            SyntaxKind::Boolean(value) => Some(constant(Value::Bool(*value), range)),
            SyntaxKind::Name(name) => {
                let index = self.find_variable(name, range)?;
                let value_type = self.variables[index.0].value_type?;
                Some(Self::read_variable(index, value_type, range))
            }
            SyntaxKind::Negate(operand) => self.check_negation(operand, range),
            SyntaxKind::Not(operand) => {
                let operand = self.check_as(operand, ValueType::Bool)?;
                Some(Expression {
                    kind: ExpressionKind::Not(Box::new(operand)),
                    value_type: ValueType::Bool,
                    range,
                })
            }
            SyntaxKind::Arithmetic { first, rest } => {
                let mut result = self.check_value(first);
                for (position, step) in rest.iter().enumerate() {
                    let operand = self.check_value(&step.operand);
                    let left_literal = (position == 0).then_some(first.as_ref());
                    result = match (result, operand) {
                        (Some(left), Some(operand)) => self.add_step(
                            left,
                            left_literal,
                            step.operator,
                            step.operator_range,
                            operand,
                            &step.operand,
                        ),
                        _ => None,
                    };
                }
                let result = result?;
                Some(Expression { range, ..result })
            }
            SyntaxKind::Comparison {
                operator,
                operator_range,
                left,
                right,
            } => self.check_comparison(*operator, *operator_range, left, right, range),
            SyntaxKind::Logic { operator, operands } => {
                let checked: Vec<_> = operands
                    .iter()
                    .map(|operand| self.check_as(operand, ValueType::Bool))
                    .collect();
                Some(Expression {
                    kind: ExpressionKind::Logic {
                        operator: *operator,
                        operands: checked.into_iter().collect::<Option<_>>()?,
                    },
                    value_type: ValueType::Bool,
                    range,
                })
            }
            SyntaxKind::Call {
                function,
                arguments,
            } => self.check_call_value(function, arguments, range),
            SyntaxKind::Conversion { target, arguments } => {
                self.check_conversion(*target, arguments, range)
            }
        }
    }

    pub(super) fn read_variable(
        index: VariableIndex,
        value_type: ValueType,
        range: SourceRange,
    ) -> Expression {
        Expression {
            kind: ExpressionKind::Variable(index),
            value_type,
            range,
        }
    }

    fn check_negation(
        &mut self,
        operand: &syntax_tree::Expression,
        range: SourceRange,
    ) -> Option<Expression> {
        let operand = widen(self.check_value(operand)?);
        let value_type = operand.value_type;
        if value_type == ValueType::Bool {
            self.report(
                DiagnosticCode::WrongOperandType,
                range,
                "`-` does not work on `bool`",
                "arithmetic works on numbers; the opposite of a `bool` is written `!`",
            );
            return None;
        }
        Some(Expression {
            kind: ExpressionKind::Negate(Box::new(operand)),
            value_type,
            range,
        })
    }
}

impl BodyChecker<'_, '_> {
    /// Joins a value and the operand behind it. `left_syntax` is there when the value could be a
    /// literal.
    pub(super) fn add_step(
        &mut self,
        left: Expression,
        left_syntax: Option<&syntax_tree::Expression>,
        operator: ArithmeticOperator,
        operator_range: SourceRange,
        right: Expression,
        right_syntax: &syntax_tree::Expression,
    ) -> Option<Expression> {
        let value_type = self.common_number_type(
            (&left, left_syntax),
            &operator.to_string(),
            operator_range,
            (&right, Some(right_syntax)),
        )?;
        if operator == ArithmeticOperator::Remainder && value_type == ValueType::Float {
            self.report(
                DiagnosticCode::WrongOperandType,
                operator_range,
                "`%` does not work on `float`",
                "the remainder of a division exists for `int` only",
            );
            return None;
        }
        let range = left.range.to(right.range);
        Some(apply_step(left, operator, right, range))
    }

    /// The type in which two numbers meet; anything else is reported.
    fn common_number_type(
        &mut self,
        (left, left_syntax): (&Expression, Option<&syntax_tree::Expression>),
        operator: &str,
        operator_range: SourceRange,
        (right, right_syntax): (&Expression, Option<&syntax_tree::Expression>),
    ) -> Option<ValueType> {
        let left_type = widened(left.value_type);
        let right_type = widened(right.value_type);
        let has_bool = left_type == ValueType::Bool || right_type == ValueType::Bool;
        if left_type == right_type && !has_bool {
            return Some(left_type);
        }
        let literal = if has_bool {
            None
        } else if right_type == ValueType::Float {
            left_syntax
        } else {
            right_syntax
        };
        let edit = literal.and_then(|literal| Some((literal, self.as_float_literal(literal)?)));
        let message = format!(
            "`{operator}` does not work on `{}` and `{}`",
            left.value_type, right.value_type
        );
        let reason = if has_bool {
            "a `bool` is not a number; two of them can only be compared with `==` and `!=`"
        } else {
            NO_IMPLICIT_CONVERSION
        };
        let diagnostic = match edit {
            Some((literal, replacement)) => Diagnostic::new(
                DiagnosticCode::WrongOperandType,
                literal.range,
                message,
                reason,
            )
            .with_edit(literal.range, replacement),
            None => Diagnostic::new(
                DiagnosticCode::WrongOperandType,
                operator_range,
                message,
                reason,
            ),
        };
        self.program.diagnostics.push(diagnostic);
        None
    }

    fn check_comparison(
        &mut self,
        operator: ComparisonOperator,
        operator_range: SourceRange,
        left_syntax: &syntax_tree::Expression,
        right_syntax: &syntax_tree::Expression,
        range: SourceRange,
    ) -> Option<Expression> {
        let left = self.check_value(left_syntax);
        let right = self.check_value(right_syntax);
        let (left, right) = (left?, right?);
        let compares_bools = matches!(
            operator,
            ComparisonOperator::Equal | ComparisonOperator::NotEqual
        ) && left.value_type == ValueType::Bool
            && right.value_type == ValueType::Bool;
        if !compares_bools {
            self.common_number_type(
                (&left, Some(left_syntax)),
                &operator.to_string(),
                operator_range,
                (&right, Some(right_syntax)),
            )?;
        }
        Some(Expression {
            kind: ExpressionKind::Comparison {
                operator,
                left: Box::new(widen(left)),
                right: Box::new(widen(right)),
            },
            value_type: ValueType::Bool,
            range,
        })
    }

    fn check_call_value(
        &mut self,
        function: &Name,
        arguments: &[syntax_tree::Expression],
        range: SourceRange,
    ) -> Option<Expression> {
        let (call, result) = self.check_call(function, arguments, range);
        match result {
            ResultType::Value(value_type) => Some(Expression {
                kind: ExpressionKind::Call(call?),
                value_type,
                range,
            }),
            ResultType::Nothing => {
                self.report(
                    DiagnosticCode::NoValue,
                    range,
                    format!("`{}` returns nothing", function.text),
                    "a call of a `void` function is a statement, not a value",
                );
                None
            }
            ResultType::Invalid => None,
        }
    }

    pub(super) fn check_call(
        &mut self,
        function: &Name,
        arguments: &[syntax_tree::Expression],
        range: SourceRange,
    ) -> (Option<Call>, ResultType) {
        let Some(index) = self.find_function(function) else {
            for argument in arguments {
                self.check_any(argument);
            }
            return (None, ResultType::Invalid);
        };
        let signature = &self.program.signatures[index];
        let result = signature.result;
        let parameter_count = signature.parameters.len();
        if signature.knows_parameters && parameter_count != arguments.len() {
            let name_range = signature.name_range;
            self.program.diagnostics.push(
                wrong_argument_count(&function.text, parameter_count, arguments.len(), range)
                    .with_related(name_range, "it is declared here"),
            );
        }
        let checked: Vec<_> = arguments
            .iter()
            .enumerate()
            .map(|(position, argument)| {
                let parameters = &self.program.signatures[index].parameters;
                match parameters.get(position).copied().flatten() {
                    Some(expected) => self.check_as(argument, expected),
                    None => {
                        self.check_any(argument);
                        None
                    }
                }
            })
            .collect();
        let call = checked
            .into_iter()
            .collect::<Option<_>>()
            .map(|arguments| Call {
                function: FunctionIndex(index),
                arguments,
                range,
            });
        (call, result)
    }

    /// Finds a function. An unknown name is reported once for the whole program.
    fn find_function(&mut self, function: &Name) -> Option<usize> {
        let name = function.text.as_str();
        if self.visible.contains_key(name) {
            self.report(
                DiagnosticCode::UnknownFunction,
                function.range,
                format!("`{name}` is a variable, not a function"),
                "only a function can be called",
            );
            return None;
        }
        if let Some(index) = self.program.function_indexes.get(name) {
            return Some(*index);
        }
        if self.is_refused(name) {
            return None;
        }
        if let Some(value_type) = cpp_type(name) {
            self.program.diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::UnknownType,
                    function.range,
                    format!("Nerez has no type `{name}`"),
                    format!("a conversion is written as `{value_type}(value)`"),
                )
                .with_edit(function.range, value_type.to_string()),
            );
            return None;
        }
        if let Some(diagnostic) = self.program.reported_functions.get(name) {
            self.program.add_further_use(*diagnostic, function.range);
            return None;
        }
        self.program
            .reported_functions
            .insert(name.to_string(), self.program.diagnostics.len());
        self.report(
            DiagnosticCode::UnknownFunction,
            function.range,
            format!("unknown function `{name}`"),
            "no file of the program defines it",
        );
        None
    }

    fn check_conversion(
        &mut self,
        target: ValueType,
        arguments: &[syntax_tree::Expression],
        range: SourceRange,
    ) -> Option<Expression> {
        let [argument] = arguments else {
            let diagnostic = wrong_argument_count(&target.to_string(), 1, arguments.len(), range);
            self.program.diagnostics.push(diagnostic);
            for argument in arguments {
                self.check_any(argument);
            }
            return None;
        };
        let operand = self.check_value(argument)?;
        let found = operand.value_type;
        if found == ValueType::Bool || target == ValueType::Bool {
            let reason = if target == ValueType::Bool {
                "a comparison gives a `bool`, for example `x != 0`"
            } else {
                "only numbers are converted; choose the number with `if`"
            };
            self.report(
                DiagnosticCode::ImpossibleConversion,
                range,
                format!("there is no conversion from `{found}` to `{target}`"),
                reason,
            );
            return None;
        }
        Some(Expression {
            kind: ExpressionKind::Conversion(Box::new(operand)),
            value_type: target,
            range,
        })
    }
}

fn wrong_argument_count(
    function: &str,
    expected: usize,
    found: usize,
    range: SourceRange,
) -> Diagnostic {
    let noun = if expected == 1 {
        "argument"
    } else {
        "arguments"
    };
    Diagnostic::new(
        DiagnosticCode::WrongArgumentCount,
        range,
        format!("`{function}` takes {expected} {noun}, found {found}"),
        "every parameter gets exactly one argument; there are no default arguments",
    )
}

pub(super) fn constant(value: Value, range: SourceRange) -> Expression {
    Expression {
        kind: ExpressionKind::Constant(value),
        value_type: value.value_type(),
        range,
    }
}

/// Adds an operand to a value. Operators apply from left to right, so a value that is arithmetic
/// itself only gets one more step.
pub(super) fn apply_step(
    left: Expression,
    operator: ArithmeticOperator,
    right: Expression,
    range: SourceRange,
) -> Expression {
    let left = widen(left);
    let step = ArithmeticStep {
        operator,
        operand: widen(right),
        range,
    };
    let value_type = left.value_type;
    let kind = match left.kind {
        ExpressionKind::Arithmetic { first, mut rest } => {
            rest.push(step);
            ExpressionKind::Arithmetic { first, rest }
        }
        kind => ExpressionKind::Arithmetic {
            first: Box::new(Expression { kind, ..left }),
            rest: vec![step],
        },
    };
    Expression {
        kind,
        value_type,
        range,
    }
}

fn widened(value_type: ValueType) -> ValueType {
    match value_type {
        ValueType::Byte => ValueType::Int,
        other => other,
    }
}

/// Turns a `byte` into an `int`; other values stay as they are.
fn widen(value: Expression) -> Expression {
    if value.value_type != ValueType::Byte {
        return value;
    }
    Expression {
        value_type: ValueType::Int,
        range: value.range,
        kind: ExpressionKind::Conversion(Box::new(value)),
    }
}
