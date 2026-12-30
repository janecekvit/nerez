//! Expressions.

use super::statements::{compound_operator, step_operator};
use super::{Parsed, Parser, Reported, cpp_type, value_type};
use crate::diagnostics::DiagnosticCode;
use crate::lexer::TokenKind;
use crate::source::SourceRange;
use crate::syntax_tree::{ArithmeticStep, Expression, ExpressionKind, Name};
use crate::values::{ArithmeticOperator, ComparisonOperator, LogicOperator, ValueType};

impl Parser<'_> {
    /// Reads an expression and refuses an assignment behind it.
    pub(super) fn parse_expression(&mut self) -> Parsed<Expression> {
        let expression = self.parse_operators()?;
        let is_assignment = self.kind() == TokenKind::Assign
            || compound_operator(self.kind()).is_some()
            || step_operator(self.kind()).is_some();
        if is_assignment {
            return Err(self.refuse_assignment());
        }
        Ok(expression)
    }

    fn refuse_assignment(&mut self) -> Reported {
        let range = self.range();
        let operator = self.token_text(self.next);
        self.report(
            DiagnosticCode::AssignmentAsExpression,
            range,
            format!("`{operator}` has no value"),
            "an assignment is a statement of its own; a comparison is written `==`",
        );
        Reported
    }

    pub(super) fn starts_expression(&self, index: usize) -> bool {
        matches!(
            self.kind_at(index),
            TokenKind::Identifier
                | TokenKind::IntegerLiteral(_)
                | TokenKind::FloatLiteral(_)
                | TokenKind::StringLiteral
                | TokenKind::InvalidLiteral
                | TokenKind::True
                | TokenKind::False
                | TokenKind::LeftParenthesis
                | TokenKind::Minus
                | TokenKind::Not
        ) || value_type(self.kind_at(index)).is_some()
            || self.token_text(index) == "static_cast"
    }

    /// Reads operators and their operands; what follows is up to the caller.
    pub(super) fn parse_operators(&mut self) -> Parsed<Expression> {
        self.parse_logic(LogicOperator::Or)
    }

    fn parse_logic(&mut self, operator: LogicOperator) -> Parsed<Expression> {
        let symbol = match operator {
            LogicOperator::Or => TokenKind::OrOr,
            LogicOperator::And => TokenKind::AndAnd,
        };
        let parse_operand = |parser: &mut Self| match operator {
            LogicOperator::Or => parser.parse_logic(LogicOperator::And),
            LogicOperator::And => parser.parse_comparison(),
        };
        let first = parse_operand(self)?;
        if self.kind() != symbol {
            return Ok(first);
        }
        let start = first.range;
        let mut operands = vec![first];
        while self.accept(symbol) {
            operands.push(parse_operand(self)?);
        }
        Ok(Expression {
            kind: ExpressionKind::Logic { operator, operands },
            range: start.to(self.previous_range()),
        })
    }

    fn parse_comparison(&mut self) -> Parsed<Expression> {
        let left = self.parse_arithmetic(additive_operator, |parser| {
            parser.parse_arithmetic(multiplicative_operator, Self::parse_unary)
        })?;
        let Some(operator) = comparison_operator(self.kind()) else {
            return Ok(left);
        };
        let operator_range = self.range();
        self.advance();
        let right = self.parse_arithmetic(additive_operator, |parser| {
            parser.parse_arithmetic(multiplicative_operator, Self::parse_unary)
        })?;
        if comparison_operator(self.kind()).is_some() {
            let range = self.range();
            self.report(
                DiagnosticCode::ChainedComparison,
                range,
                "comparisons cannot be chained",
                "join two comparisons with `&&`, or put one of them in parentheses",
            );
            return Err(Reported);
        }
        let range = left.range.to(right.range);
        Ok(Expression {
            kind: ExpressionKind::Comparison {
                operator,
                operator_range,
                left: Box::new(left),
                right: Box::new(right),
            },
            range,
        })
    }

    fn parse_arithmetic(
        &mut self,
        operator_of: fn(TokenKind) -> Option<ArithmeticOperator>,
        parse_operand: fn(&mut Self) -> Parsed<Expression>,
    ) -> Parsed<Expression> {
        let first = parse_operand(self)?;
        let mut rest = Vec::new();
        while let Some(operator) = operator_of(self.kind()) {
            let operator_range = self.range();
            self.advance();
            rest.push(ArithmeticStep {
                operator,
                operator_range,
                operand: parse_operand(self)?,
            });
        }
        if rest.is_empty() {
            return Ok(first);
        }
        let range = first.range.to(self.previous_range());
        Ok(Expression {
            kind: ExpressionKind::Arithmetic {
                first: Box::new(first),
                rest,
            },
            range,
        })
    }

    fn parse_unary(&mut self) -> Parsed<Expression> {
        let start = self.range();
        let operator = self.kind();
        if !matches!(operator, TokenKind::Minus | TokenKind::Not) {
            return self.parse_primary();
        }
        if operator == TokenKind::Minus
            && let TokenKind::IntegerLiteral(magnitude) = self.kind_at(self.next + 1)
        {
            self.advance();
            self.advance();
            return Ok(Expression {
                kind: ExpressionKind::Integer(0_i64.wrapping_sub_unsigned(magnitude)),
                range: start.to(self.previous_range()),
            });
        }
        self.nested(|parser| {
            parser.advance();
            let operand = Box::new(parser.parse_unary()?);
            let range = start.to(operand.range);
            let kind = if operator == TokenKind::Minus {
                ExpressionKind::Negate(operand)
            } else {
                ExpressionKind::Not(operand)
            };
            Ok(Expression { kind, range })
        })
    }

    fn parse_primary(&mut self) -> Parsed<Expression> {
        let range = self.range();
        let kind = match self.kind() {
            _ if self.is_word_as_value() => {
                ExpressionKind::Name(self.token_text(self.next).to_string())
            }
            TokenKind::IntegerLiteral(magnitude) => self.integer_literal(magnitude),
            TokenKind::FloatLiteral(value) => ExpressionKind::Float(value),
            TokenKind::True => ExpressionKind::Boolean(true),
            TokenKind::False => ExpressionKind::Boolean(false),
            TokenKind::InvalidLiteral => ExpressionKind::Invalid,
            TokenKind::LeftParenthesis => {
                if let Some(target) = self.cast_target(self.next + 1, TokenKind::RightParenthesis)
                    && self.starts_expression(self.next + 3)
                {
                    return self.nested(|parser| parser.parse_cpp_cast(target));
                }
                return self.nested(Self::parse_parentheses);
            }
            TokenKind::CppWord
                if self.token_text(self.next) == "static_cast"
                    && self.kind_at(self.next + 1) == TokenKind::Less
                    && self.kind_at(self.next + 4) == TokenKind::LeftParenthesis =>
            {
                if let Some(target) = self.cast_target(self.next + 2, TokenKind::Greater) {
                    return self.parse_static_cast(target);
                }
                return Err(self.unexpected("a value", ""));
            }
            TokenKind::Identifier => {
                let text = self.token_text(self.next).to_string();
                if self.kind_at(self.next + 1) != TokenKind::LeftParenthesis {
                    ExpressionKind::Name(text)
                } else {
                    self.advance();
                    let arguments = self.nested(Self::parse_arguments)?;
                    return Ok(Expression {
                        kind: ExpressionKind::Call {
                            function: Name { text, range },
                            arguments,
                        },
                        range: range.to(self.previous_range()),
                    });
                }
            }
            kind => {
                if let Some(target) = value_type(kind)
                    && self.kind_at(self.next + 1) == TokenKind::LeftParenthesis
                {
                    self.advance();
                    return self.parse_conversion(target, range);
                }
                if step_operator(kind).is_some() {
                    return Err(self.refuse_assignment());
                }
                if kind == TokenKind::Mut {
                    self.report(
                        DiagnosticCode::NotSupportedYet,
                        range,
                        "a `mut` argument is not supported yet",
                        "a function returns the new value in this version",
                    );
                    return Err(Reported);
                }
                return Err(self.unexpected(
                    "a value",
                    "a value is a literal, a variable, a call or an operator with its operands",
                ));
            }
        };
        self.advance();
        Ok(Expression { kind, range })
    }

    fn integer_literal(&mut self, magnitude: u64) -> ExpressionKind {
        if let Ok(value) = i64::try_from(magnitude) {
            return ExpressionKind::Integer(value);
        }
        let range = self.range();
        self.report(
            DiagnosticCode::NumberTooLarge,
            range,
            format!("the number `{}` is too large", self.token_text(self.next)),
            "an `int` is at most 9223372036854775807; only its negative has one more",
        );
        ExpressionKind::Invalid
    }

    fn parse_parentheses(&mut self) -> Parsed<Expression> {
        let start = self.range();
        self.advance();
        let inner = self.parse_expression()?;
        self.expect(
            TokenKind::RightParenthesis,
            "`)`",
            "every `(` is closed by a `)`",
        )?;
        Ok(Expression {
            kind: inner.kind,
            range: start.to(self.previous_range()),
        })
    }

    /// Reads arguments from their `(` to their `)`.
    fn parse_arguments(&mut self) -> Parsed<Vec<Expression>> {
        self.advance();
        let mut arguments = Vec::new();
        if self.accept(TokenKind::RightParenthesis) {
            return Ok(arguments);
        }
        loop {
            arguments.push(self.parse_expression()?);
            if !self.accept(TokenKind::Comma) {
                self.expect(
                    TokenKind::RightParenthesis,
                    "`,` or `)`",
                    "arguments are separated by `,`",
                )?;
                return Ok(arguments);
            }
        }
    }

    fn parse_conversion(&mut self, target: ValueType, start: SourceRange) -> Parsed<Expression> {
        let arguments = self.nested(Self::parse_arguments)?;
        Ok(Expression {
            kind: ExpressionKind::Conversion { target, arguments },
            range: start.to(self.previous_range()),
        })
    }

    /// The type of a cast whose name stands at the index, before the closing symbol.
    fn cast_target(&self, index: usize, closing: TokenKind) -> Option<ValueType> {
        if self.kind_at(index + 1) != closing || self.names_variable(index) {
            return None;
        }
        value_type(self.kind_at(index)).or_else(|| cpp_type(self.token_text(index)))
    }

    /// Reads `(int)value`.
    fn parse_cpp_cast(&mut self, target: ValueType) -> Parsed<Expression> {
        let start = self.range();
        let cast = start.to(self.tokens[self.next + 2].range);
        let diagnostic = self.diagnostics.len();
        self.report(
            DiagnosticCode::NotInNerez,
            cast,
            "Nerez has no cast in front of a value",
            "a conversion is written as `int(value)`",
        );
        self.next += 3;
        let has_parentheses = self.kind() == TokenKind::LeftParenthesis;
        let operand = self.parse_unary()?;
        if has_parentheses {
            self.add_edit(diagnostic, cast, target.to_string());
        } else {
            self.add_edit(diagnostic, cast, format!("{target}("));
            self.add_edit(diagnostic, operand.range.end_point(), ")".to_string());
        }
        let range = start.to(operand.range);
        Ok(Expression {
            kind: ExpressionKind::Conversion {
                target,
                arguments: vec![operand],
            },
            range,
        })
    }

    /// Reads `static_cast<int>(value)`.
    fn parse_static_cast(&mut self, target: ValueType) -> Parsed<Expression> {
        let start = self.range();
        let cast = start.to(self.tokens[self.next + 3].range);
        let diagnostic = self.diagnostics.len();
        self.report(
            DiagnosticCode::NotInNerez,
            cast,
            "Nerez has no `static_cast`",
            "a conversion is written as `int(value)`",
        );
        self.add_edit(diagnostic, cast, target.to_string());
        self.next += 4;
        self.parse_conversion(target, start)
    }
}

fn additive_operator(kind: TokenKind) -> Option<ArithmeticOperator> {
    match kind {
        TokenKind::Plus => Some(ArithmeticOperator::Add),
        TokenKind::Minus => Some(ArithmeticOperator::Subtract),
        _ => None,
    }
}

fn multiplicative_operator(kind: TokenKind) -> Option<ArithmeticOperator> {
    match kind {
        TokenKind::Star => Some(ArithmeticOperator::Multiply),
        TokenKind::Slash => Some(ArithmeticOperator::Divide),
        TokenKind::Percent => Some(ArithmeticOperator::Remainder),
        _ => None,
    }
}

fn comparison_operator(kind: TokenKind) -> Option<ComparisonOperator> {
    match kind {
        TokenKind::Equal => Some(ComparisonOperator::Equal),
        TokenKind::NotEqual => Some(ComparisonOperator::NotEqual),
        TokenKind::Less => Some(ComparisonOperator::Less),
        TokenKind::LessOrEqual => Some(ComparisonOperator::LessOrEqual),
        TokenKind::Greater => Some(ComparisonOperator::Greater),
        TokenKind::GreaterOrEqual => Some(ComparisonOperator::GreaterOrEqual),
        _ => None,
    }
}
