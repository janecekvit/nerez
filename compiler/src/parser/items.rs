//! Functions and tests.

use super::{Parsed, Parser, Reported, is_reserved_type, value_type};
use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::lexer::{TokenKind, decode_string};
use crate::source::SourceRange;
use crate::syntax_tree::{Block, Body, Function, Parameter, Program, Test, TypeName};

impl Parser<'_> {
    pub(super) fn parse_items(&mut self, program: &mut Program) {
        while self.kind() != TokenKind::EndOfFile {
            let start = self.next;
            let parsed = match self.kind() {
                TokenKind::Semicolon => {
                    self.refuse_empty_statement();
                    continue;
                }
                TokenKind::Test => self.parse_test().map(|test| program.tests.push(test)),
                _ => self
                    .parse_function()
                    .map(|function| program.functions.push(function)),
            };
            if parsed.is_err() {
                self.skip_item(start, program);
            }
        }
    }

    fn parse_function(&mut self) -> Parsed<Function> {
        const REASON: &str = "a program consists of functions and tests";
        let start = self.range();
        if self.kind() == TokenKind::Mut {
            return Err(self.refuse_global());
        }
        let starts_type = matches!(
            self.kind(),
            TokenKind::Identifier | TokenKind::Void | TokenKind::Auto | TokenKind::Const
        ) || value_type(self.kind()).is_some()
            || (self.kind() == TokenKind::ReservedWord
                && is_reserved_type(self.token_text(self.next)));
        if !starts_type {
            return Err(self.unexpected("a function or a test", REASON));
        }
        let result = self.parse_type()?;
        self.refuse_reference(false);
        let name = self.expect_name(
            "the name of a function",
            "a function starts with the type of its result and its name",
        )?;
        if matches!(self.kind(), TokenKind::Assign | TokenKind::Semicolon) {
            self.next -= 1;
            return Err(self.refuse_global());
        }
        let (parameters, knows_parameters) = self.parse_parameters()?;
        if self.is_word("fails") {
            self.unexpected("`{`", "");
            self.advance();
        }
        if self.kind() == TokenKind::Semicolon {
            let declaration = start.to(self.range());
            self.diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::NotInNerez,
                    declaration,
                    format!("`{}` is declared without a body", name.text),
                    "a function can be called before its definition, so there are no declarations",
                )
                .with_edit(declaration, ""),
            );
            return Err(Reported);
        }
        let body = self.parse_function_body()?;
        Ok(Function {
            result,
            name,
            parameters,
            knows_parameters,
            body,
        })
    }

    fn refuse_global(&mut self) -> Reported {
        let range = self.range();
        self.report(
            DiagnosticCode::NotSupportedYet,
            range,
            "a variable outside a function is not supported yet",
            "variables live in functions; pass the value as a parameter",
        );
        Reported
    }

    fn parse_parameters(&mut self) -> Parsed<(Vec<Parameter>, bool)> {
        let opening = self.next;
        self.expect(
            TokenKind::LeftParenthesis,
            "`(`",
            "the parameters of a function stand in parentheses",
        )?;
        let mut parameters = Vec::new();
        if self.accept(TokenKind::RightParenthesis) {
            return Ok((parameters, true));
        }
        loop {
            let parameter = self.parse_parameter().and_then(|parameter| {
                if matches!(self.kind(), TokenKind::Comma | TokenKind::RightParenthesis) {
                    Ok(parameter)
                } else {
                    Err(self.unexpected("`,` or `)`", "parameters are separated by `,`"))
                }
            });
            match parameter {
                Ok(parameter) => parameters.push(parameter),
                Err(reported) => {
                    let closing = self
                        .closing_parenthesis(opening, false)
                        .filter(|closing| *closing >= self.next)
                        .ok_or(reported)?;
                    self.next = closing + 1;
                    self.remember_skipped(opening);
                    return Ok((parameters, false));
                }
            }
            if self.accept(TokenKind::RightParenthesis) {
                return Ok((parameters, true));
            }
            self.advance();
        }
    }

    fn parse_parameter(&mut self) -> Parsed<Parameter> {
        let is_mutable = self.kind() == TokenKind::Mut;
        if is_mutable {
            let range = self.range();
            self.report(
                DiagnosticCode::NotSupportedYet,
                range,
                "a `mut` parameter is not supported yet",
                "return the new value, or copy the parameter to a `mut` variable",
            );
            self.advance();
        }
        let type_name: TypeName = self.parse_type()?;
        self.refuse_reference(true);
        let name = self.expect_variable_name(
            "the name of a parameter",
            "every parameter has a type and a name",
            &[TokenKind::Comma, TokenKind::RightParenthesis],
        )?;
        Ok(Parameter {
            is_mutable,
            type_name,
            name,
        })
    }

    fn parse_test(&mut self) -> Parsed<Test> {
        self.advance();
        let name_range = self.range();
        if self.kind() != TokenKind::StringLiteral {
            return Err(self.unexpected(
                "the name of the test",
                "a test is written as `test \"name\" { ... }`",
            ));
        }
        let name = decode_string(self.token_text(self.next));
        self.advance();
        let body = self.parse_function_body()?;
        Ok(Test {
            name,
            name_range,
            body,
        })
    }

    fn parse_function_body(&mut self) -> Parsed<Body> {
        if self.kind() != TokenKind::LeftBrace {
            return Err(self.unexpected("`{`", "the body stands in braces"));
        }
        self.lacks_closing_brace = false;
        let block = self.parse_block();
        if self.lacks_closing_brace {
            self.may_have_skipped_return = true;
        } else {
            self.refuse_code_behind_body(&block);
        }
        self.words_as_names.clear();
        Ok(Body {
            block,
            skipped_names: std::mem::take(&mut self.skipped_names),
            may_have_skipped_return: std::mem::take(&mut self.may_have_skipped_return),
        })
    }

    /// One `}` too many ends the function early. The rest of its code is then a consequence of that
    /// mistake, up to the `}` that closes nothing.
    fn refuse_code_behind_body(&mut self, block: &Block) {
        let Some(unmatched) = self.unmatched_brace() else {
            return;
        };
        self.next = unmatched;
        let end_of_body = SourceRange {
            start: block.range.end - 1,
            ..block.range
        };
        self.diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::UnexpectedToken,
                self.range(),
                "this `}` closes nothing",
                "every `}` belongs to one `{` before it",
            )
            .with_related(end_of_body, "the body above it ends here"),
        );
        self.advance();
        self.may_have_skipped_return = true;
    }

    /// The next `}` without its `{` before the next function or test.
    fn unmatched_brace(&mut self) -> Option<usize> {
        if self.next < self.balanced_until {
            return None;
        }
        let mut open = 0_usize;
        for index in self.next..self.tokens.len() {
            self.balanced_until = index;
            match self.kind_at(index) {
                TokenKind::LeftBrace => open += 1,
                TokenKind::RightBrace if open > 0 => open -= 1,
                TokenKind::RightBrace => return Some(index),
                _ if open == 0 && (self.starts_test(index) || self.starts_header(index)) => {
                    return None;
                }
                _ => {}
            }
        }
        None
    }

    pub(super) fn refuse_empty_statement(&mut self) {
        let range = self.range();
        self.diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::UnexpectedToken,
                range,
                "this `;` ends nothing",
                "there is no empty statement, and no `;` behind a block or a function",
            )
            .with_edit(range, ""),
        );
        self.advance();
    }

    fn skip_item(&mut self, start: usize, program: &mut Program) {
        if self.next == start {
            self.advance();
        }
        let first_word = self.token_text(start);
        let is_template = first_word == "template";
        let mut end_of_header = None;
        loop {
            match self.kind() {
                TokenKind::EndOfFile => break,
                TokenKind::Semicolon => {
                    self.advance();
                    break;
                }
                TokenKind::LeftBrace => {
                    end_of_header = Some(self.next);
                    self.skip_braces();
                    self.accept(TokenKind::Semicolon);
                    break;
                }
                _ if !is_template && self.starts_item(self.next) => break,
                _ => self.advance(),
            }
        }
        if let Some(unmatched) = self.unmatched_brace() {
            self.next = unmatched;
            self.advance();
        }
        // The names inside a namespace would be names of the program.
        let end_of_names = end_of_header
            .filter(|_| first_word != "namespace")
            .unwrap_or(self.next);
        let names: Vec<String> = self.names_between(start, end_of_names).collect();
        program.refused_names.extend(names);
        self.skipped_names.clear();
        self.words_as_names.clear();
        self.may_have_skipped_return = false;
    }
}
