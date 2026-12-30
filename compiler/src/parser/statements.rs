//! Statements and blocks.

use super::{Parsed, Parser, Reported, cpp_type, is_reserved_type, value_type};
use crate::diagnostics::{DiagnosticCode, Edit, Related};
use crate::lexer::TokenKind;
use crate::source::SourceRange;
use crate::syntax_tree::{
    Block, Branch, Expression, ExpressionKind, Name, Statement, StatementKind, TypeNameKind,
};
use crate::values::ArithmeticOperator;

struct ForHeader {
    initializer: Option<Box<Statement>>,
    condition: Option<Expression>,
    step: Option<Box<Statement>>,
}

impl Parser<'_> {
    /// Reads a block from its `{`. Mistakes inside are reported and skipped.
    pub(super) fn parse_block(&mut self) -> Block {
        let opening = self.range();
        self.advance();
        let outer_words = self.words_as_names.len();
        let mut statements = Vec::new();
        while !self.lacks_closing_brace {
            match self.kind() {
                TokenKind::RightBrace => {
                    self.advance();
                    break;
                }
                TokenKind::Semicolon => self.refuse_empty_statement(),
                _ if self.kind() == TokenKind::EndOfFile || self.starts_item(self.next) => {
                    self.refuse_missing_brace(opening);
                }
                _ => {
                    let start = self.next;
                    match self.parse_statement() {
                        Ok(statement) => statements.push(statement),
                        Err(Reported) => self.skip_statement(start),
                    }
                }
            }
        }
        self.words_as_names.truncate(outer_words);
        Block {
            statements,
            range: opening.to(self.previous_range()),
        }
    }

    fn refuse_missing_brace(&mut self, opening: SourceRange) {
        self.lacks_closing_brace = true;
        let diagnostics_before = self.diagnostics.len();
        self.unexpected("`}`", "every `{` is closed by a `}`");
        if let Some(diagnostic) = self.diagnostics.get_mut(diagnostics_before) {
            diagnostic.related.push(Related {
                message: "the block starts here".to_string(),
                range: opening,
            });
        }
    }

    fn skip_statement(&mut self, start: usize) {
        loop {
            let starts_statement = matches!(
                self.kind(),
                TokenKind::Assert
                    | TokenKind::Break
                    | TokenKind::Continue
                    | TokenKind::For
                    | TokenKind::If
                    | TokenKind::Mut
                    | TokenKind::Return
                    | TokenKind::While
            );
            match self.kind() {
                TokenKind::EndOfFile | TokenKind::RightBrace => break,
                TokenKind::Semicolon => {
                    self.advance();
                    if self.kind() != TokenKind::Else {
                        break;
                    }
                }
                TokenKind::LeftBrace => {
                    self.skip_braces();
                    self.accept(TokenKind::Semicolon);
                    let goes_on = self.kind() == TokenKind::Else || self.token_text(start) == "do";
                    if !goes_on {
                        break;
                    }
                }
                _ if self.next > start
                    && (self.starts_item(self.next)
                        || (starts_statement && self.is_first_on_line())) =>
                {
                    break;
                }
                _ => self.advance(),
            }
        }
        self.remember_skipped(start);
    }

    fn is_first_on_line(&self) -> bool {
        self.text[self.previous_range().end..self.range().start].contains('\n')
    }

    fn parse_statement(&mut self) -> Parsed<Statement> {
        let start = self.range();
        let kind = match self.kind() {
            _ if self.is_word_as_target() => {
                let kind = self.parse_simple_statement()?;
                self.expect_semicolon()?;
                kind
            }
            TokenKind::LeftBrace => {
                StatementKind::Block(self.nested(|parser| Ok(parser.parse_block()))?)
            }
            TokenKind::If => self.parse_if()?,
            TokenKind::While => self.parse_while()?,
            TokenKind::For => {
                let outer_words = self.words_as_names.len();
                let parsed = self.parse_for();
                self.words_as_names.truncate(outer_words);
                parsed?
            }
            TokenKind::Break => {
                self.advance();
                self.expect_semicolon()?;
                StatementKind::Break
            }
            TokenKind::Continue => {
                self.advance();
                self.expect_semicolon()?;
                StatementKind::Continue
            }
            TokenKind::Return => {
                self.advance();
                let has_value =
                    !matches!(self.kind(), TokenKind::Semicolon | TokenKind::RightBrace);
                let value = if has_value {
                    Some(self.parse_expression()?)
                } else {
                    None
                };
                self.expect_semicolon()?;
                StatementKind::Return(value)
            }
            TokenKind::Assert => {
                self.advance();
                let condition = self.parse_expression()?;
                self.expect_semicolon()?;
                StatementKind::Assert(condition)
            }
            _ => {
                let kind = self.parse_simple_statement()?;
                self.expect_semicolon()?;
                kind
            }
        };
        Ok(Statement {
            kind,
            range: start.to(self.previous_range()),
        })
    }

    fn parse_if(&mut self) -> Parsed<StatementKind> {
        let mut branches = Vec::new();
        loop {
            self.advance();
            let condition = self.parse_condition()?;
            let body = self.parse_body()?;
            branches.push(Branch { condition, body });
            if !self.accept(TokenKind::Else) {
                return Ok(StatementKind::If {
                    branches,
                    otherwise: None,
                });
            }
            if self.kind() != TokenKind::If {
                let otherwise = Some(self.parse_body()?);
                return Ok(StatementKind::If {
                    branches,
                    otherwise,
                });
            }
        }
    }

    fn parse_while(&mut self) -> Parsed<StatementKind> {
        self.advance();
        let condition = self.parse_condition()?;
        self.may_have_skipped_return |= matches!(condition.kind, ExpressionKind::Invalid);
        let body = self.parse_body()?;
        Ok(StatementKind::While { condition, body })
    }

    fn parse_for(&mut self) -> Parsed<StatementKind> {
        self.advance();
        let opening = self.next;
        let has_opening = self.accept(TokenKind::LeftParenthesis);
        if !has_opening {
            self.unexpected("`(`", "a loop is written as `for (start; condition; step)`");
        }
        let header = match self.parse_for_header() {
            Ok(header) => header,
            Err(Reported) if !has_opening => return Err(Reported),
            Err(Reported) => {
                let invalid = self.skip_parentheses(opening, true)?;
                self.may_have_skipped_return = true;
                ForHeader {
                    initializer: None,
                    condition: Some(invalid),
                    step: None,
                }
            }
        };
        let body = self.parse_body()?;
        Ok(StatementKind::For {
            initializer: header.initializer,
            condition: header.condition,
            step: header.step,
            body,
        })
    }

    fn parse_for_header(&mut self) -> Parsed<ForHeader> {
        const REASON: &str = "a loop is written as `for (start; condition; step)`";
        let start = self.range();
        let initializer = if self.kind() == TokenKind::Semicolon {
            None
        } else {
            let kind = self.parse_simple_statement()?;
            let range = start.to(self.previous_range());
            Some(Box::new(Statement { kind, range }))
        };
        self.expect(TokenKind::Semicolon, "`;`", REASON)?;
        let condition = if self.kind() == TokenKind::Semicolon {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect(TokenKind::Semicolon, "`;`", REASON)?;
        let start = self.range();
        let step = if self.kind() == TokenKind::RightParenthesis {
            None
        } else {
            if !self.is_word_as_target() && self.starts_declaration() {
                return Err(self.unexpected("an assignment or a call", REASON));
            }
            let kind = self.parse_simple_statement()?;
            let range = start.to(self.previous_range());
            Some(Box::new(Statement { kind, range }))
        };
        self.expect(TokenKind::RightParenthesis, "`)`", REASON)?;
        Ok(ForHeader {
            initializer,
            condition,
            step,
        })
    }

    /// Reads a condition in parentheses. After a mistake it goes on at the body.
    fn parse_condition(&mut self) -> Parsed<Expression> {
        const REASON: &str = "a condition stands in parentheses";
        let opening = self.next;
        if !self.accept(TokenKind::LeftParenthesis) {
            return self.parse_bare_condition(REASON);
        }
        let condition = match self.parse_expression() {
            Ok(condition) => condition,
            Err(Reported) => return self.skip_parentheses(opening, false),
        };
        if !self.accept(TokenKind::RightParenthesis) {
            self.unexpected("`)`", REASON);
            if let Ok(invalid) = self.skip_parentheses(opening, false) {
                return Ok(invalid);
            }
        }
        Ok(condition)
    }

    /// Reads a condition that lacks its `(`.
    fn parse_bare_condition(&mut self, reason: &str) -> Parsed<Expression> {
        let start = SourceRange {
            end: self.range().start,
            ..self.range()
        };
        let diagnostic = self.diagnostics.len();
        self.unexpected("`(`", reason);
        let is_reported = self.diagnostics.len() > diagnostic;
        let condition = self.parse_expression()?;
        let has_closing = self.accept(TokenKind::RightParenthesis);
        if is_reported {
            self.add_edit(diagnostic, start, "(".to_string());
            if !has_closing {
                self.add_edit(diagnostic, condition.range.end_point(), ")".to_string());
            }
        }
        Ok(condition)
    }

    fn skip_parentheses(&mut self, opening: usize, is_for: bool) -> Parsed<Expression> {
        let closing = self
            .closing_parenthesis(opening, is_for)
            .filter(|closing| *closing >= self.next)
            .ok_or(Reported)?;
        self.next = closing + 1;
        self.remember_skipped(opening);
        Ok(Expression {
            kind: ExpressionKind::Invalid,
            range: self.tokens[opening].range.to(self.previous_range()),
        })
    }

    /// Reads the body of a condition or a loop, a block or a single statement.
    fn parse_body(&mut self) -> Parsed<Block> {
        if self.lacks_closing_brace {
            return Err(Reported);
        }
        self.nested(|parser| {
            if parser.kind() == TokenKind::LeftBrace {
                return Ok(parser.parse_block());
            }
            let outer_words = parser.words_as_names.len();
            let first = parser.next;
            let start = parser.range();
            let statements = match parser.parse_statement() {
                Ok(statement) => vec![statement],
                Err(Reported) => {
                    parser.skip_statement(first);
                    Vec::new()
                }
            };
            parser.words_as_names.truncate(outer_words);
            Ok(Block {
                statements,
                range: start.to(parser.previous_range()),
            })
        })
    }

    fn starts_declaration(&self) -> bool {
        let following = self.kind_at(self.next + 1);
        let word = self.token_text(self.next);
        match self.kind() {
            TokenKind::Mut | TokenKind::Const => true,
            TokenKind::ReservedWord => is_reserved_type(word),
            TokenKind::Identifier => {
                following == TokenKind::Identifier
                    || following == TokenKind::Const
                    || (following == TokenKind::Int && cpp_type(word).is_some())
            }
            TokenKind::Void | TokenKind::Auto => true,
            kind => value_type(kind).is_some() && following != TokenKind::LeftParenthesis,
        }
    }

    /// Reads a declaration, an assignment or a call without its `;`.
    fn parse_simple_statement(&mut self) -> Parsed<StatementKind> {
        if !self.is_word_as_target() && self.starts_declaration() {
            return self.parse_declaration();
        }
        let start = self.range();
        if let Some(operator) = step_operator(self.kind()) {
            self.advance();
            let operand = self.parse_operators()?;
            let target = self.assigned_name(operand)?;
            return Ok(StatementKind::Step {
                target,
                operator,
                range: start.to(self.previous_range()),
            });
        }
        if !self.starts_expression(self.next) && !self.is_word_as_target() {
            return Err(self.unexpected(
                "a statement",
                "a statement is a declaration, an assignment, a call, a condition, a loop, \
                 `return`, `assert` or a block",
            ));
        }
        let expression = self.parse_operators()?;
        let assignment = self.kind();
        if let Some(operator) = step_operator(assignment) {
            let target = self.assigned_name(expression)?;
            self.advance();
            return Ok(StatementKind::Step {
                target,
                operator,
                range: start.to(self.previous_range()),
            });
        }
        if assignment == TokenKind::Assign {
            let target = self.assigned_name(expression)?;
            self.advance();
            let value = self.parse_expression()?;
            return Ok(StatementKind::Assignment { target, value });
        }
        if let Some(operator) = compound_operator(assignment) {
            let target = self.assigned_name(expression)?;
            let operator_range = self.range();
            self.advance();
            let value = self.parse_expression()?;
            return Ok(StatementKind::CompoundAssignment {
                target,
                operator,
                operator_range,
                value,
            });
        }
        Ok(StatementKind::Expression(expression))
    }

    fn assigned_name(&mut self, target: Expression) -> Parsed<Name> {
        match target.kind {
            ExpressionKind::Name(text) => Ok(Name {
                text,
                range: target.range,
            }),
            ExpressionKind::Invalid => Err(Reported),
            _ => {
                self.report(
                    DiagnosticCode::NotAssignable,
                    target.range,
                    "only a variable can be changed",
                    "the left side of an assignment is the name of a variable",
                );
                Err(Reported)
            }
        }
    }

    fn parse_declaration(&mut self) -> Parsed<StatementKind> {
        self.refuse_const();
        let is_mutable = self.accept(TokenKind::Mut);
        let type_name = self.parse_type()?;
        self.refuse_reference(false);
        if type_name.kind == TypeNameKind::Invalid {
            return Err(Reported);
        }
        let name = self.expect_variable_name(
            "the name of a variable",
            "a declaration has a type, a name and a value",
            &[TokenKind::Assign, TokenKind::Semicolon],
        )?;
        if self.kind() == TokenKind::Semicolon {
            self.report(
                DiagnosticCode::MissingInitializer,
                name.range,
                format!("`{}` has no value", name.text),
                "every variable gets a value where it is declared",
            );
            return Err(Reported);
        }
        if self.kind() != TokenKind::Comma {
            self.expect(
                TokenKind::Assign,
                "`=`",
                "a declaration is written as `type name = value;`",
            )?;
            let value = self.parse_expression()?;
            if self.kind() != TokenKind::Comma {
                return Ok(StatementKind::Declaration {
                    is_mutable,
                    type_name,
                    name,
                    value,
                });
            }
        }
        let range = self.range();
        self.report(
            DiagnosticCode::NotInNerez,
            range,
            "one declaration declares one variable",
            "write a declaration for each variable",
        );
        Err(Reported)
    }

    /// Adds an edit to the diagnostic that was pushed at the index.
    pub(super) fn add_edit(&mut self, diagnostic: usize, range: SourceRange, replacement: String) {
        self.diagnostics[diagnostic]
            .edits
            .push(Edit { range, replacement });
    }
}

pub(super) fn step_operator(kind: TokenKind) -> Option<ArithmeticOperator> {
    match kind {
        TokenKind::Increment => Some(ArithmeticOperator::Add),
        TokenKind::Decrement => Some(ArithmeticOperator::Subtract),
        _ => None,
    }
}

pub(super) fn compound_operator(kind: TokenKind) -> Option<ArithmeticOperator> {
    match kind {
        TokenKind::PlusAssign => Some(ArithmeticOperator::Add),
        TokenKind::MinusAssign => Some(ArithmeticOperator::Subtract),
        TokenKind::StarAssign => Some(ArithmeticOperator::Multiply),
        TokenKind::SlashAssign => Some(ArithmeticOperator::Divide),
        TokenKind::PercentAssign => Some(ArithmeticOperator::Remainder),
        _ => None,
    }
}
