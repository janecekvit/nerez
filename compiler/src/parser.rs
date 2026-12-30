//! Tokens to a syntax tree.
//!
//! After a mistake the parser skips to the next place it can trust and remembers the names it has
//! skipped, so that one mistake gives one diagnostic.

mod expressions;
mod items;
mod statements;

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::lexer::{Token, TokenKind, lex};
use crate::source::{FileIndex, SourceRange};
use crate::syntax_tree::{Name, Program, TypeName, TypeNameKind};
use crate::values::ValueType;
use std::collections::HashSet;

/// How deep statements and expressions can be nested.
pub const NESTING_LIMIT: usize = 256;

/// Adds the functions and tests of one file to the program.
pub fn parse(
    file: FileIndex,
    text: &str,
    program: &mut Program,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let lexed = lex(file, text);
    diagnostics.extend(lexed.diagnostics);
    let mut parser = Parser {
        text,
        tokens: lexed.tokens,
        next: 0,
        depth: 0,
        diagnostics,
        reported_token: None,
        lacks_closing_brace: false,
        balanced_until: 0,
        skipped_names: HashSet::new(),
        words_as_names: Vec::new(),
        may_have_skipped_return: false,
    };
    parser.parse_items(program);
}

/// The mistake is in the diagnostics; the caller recovers or passes it on.
struct Reported;

type Parsed<T> = Result<T, Reported>;

struct Parser<'source> {
    text: &'source str,
    tokens: Vec<Token>,
    next: usize,
    depth: usize,
    diagnostics: &'source mut Vec<Diagnostic>,
    /// The token of the last syntax error; a second error at the same token is its consequence.
    reported_token: Option<usize>,
    /// A block ran into the next function or the end of the file, so all open blocks end.
    lacks_closing_brace: bool,
    /// Up to here every `}` at the top level is known to have its `{`.
    balanced_until: usize,
    skipped_names: HashSet<String>,
    /// Taken words that a declaration in scope uses as its name, which is already reported.
    words_as_names: Vec<&'source str>,
    may_have_skipped_return: bool,
}

impl<'source> Parser<'source> {
    fn kind(&self) -> TokenKind {
        self.tokens[self.next].kind
    }

    fn kind_at(&self, index: usize) -> TokenKind {
        self.tokens[index.min(self.tokens.len() - 1)].kind
    }

    fn range(&self) -> SourceRange {
        self.tokens[self.next].range
    }

    fn previous_range(&self) -> SourceRange {
        self.tokens[self.next - 1].range
    }

    fn token_text(&self, index: usize) -> &'source str {
        let range = self.tokens[index.min(self.tokens.len() - 1)].range;
        &self.text[range.start..range.end]
    }

    fn is_word(&self, word: &str) -> bool {
        self.kind() == TokenKind::ReservedWord && self.token_text(self.next) == word
    }

    fn advance(&mut self) {
        if self.next + 1 < self.tokens.len() {
            self.next += 1;
        }
    }

    fn accept(&mut self, kind: TokenKind) -> bool {
        let is_accepted = self.kind() == kind;
        if is_accepted {
            self.advance();
        }
        is_accepted
    }

    fn expect(&mut self, kind: TokenKind, expected: &str, reason: &str) -> Parsed<()> {
        if self.accept(kind) {
            Ok(())
        } else {
            Err(self.unexpected(expected, reason))
        }
    }

    fn expect_name(&mut self, expected: &str, reason: &str) -> Parsed<Name> {
        if self.kind() != TokenKind::Identifier {
            return Err(self.unexpected(expected, reason));
        }
        let name = Name {
            text: self.token_text(self.next).to_string(),
            range: self.range(),
        };
        self.advance();
        Ok(name)
    }

    /// Reads the name of a variable or a parameter. A taken word is reported and becomes the name,
    /// so that its uses are no new mistakes. `ends` are the tokens that show that it is a name.
    fn expect_variable_name(
        &mut self,
        expected: &str,
        reason: &str,
        ends: &[TokenKind],
    ) -> Parsed<Name> {
        let is_name =
            self.starts_taken_word(self.next) && ends.contains(&self.kind_at(self.next + 1));
        if !is_name {
            return self.expect_name(expected, reason);
        }
        let word = self.token_text(self.next);
        let range = self.range();
        let (code, taken) = match self.kind() {
            TokenKind::ReservedWord => (
                DiagnosticCode::NotSupportedYet,
                "is reserved for a later version of Nerez",
            ),
            TokenKind::CppWord | TokenKind::Const => (
                DiagnosticCode::NotInNerez,
                "is reserved, because it means something else in C++",
            ),
            TokenKind::Void | TokenKind::Auto => {
                (DiagnosticCode::UnexpectedToken, "stands for a type")
            }
            kind if value_type(kind).is_some() => (DiagnosticCode::UnexpectedToken, "is a type"),
            _ => (
                DiagnosticCode::UnexpectedToken,
                "is a part of a statement or a test",
            ),
        };
        self.report(
            code,
            range,
            format!("`{word}` cannot be a name"),
            format!("the word {taken}; choose another name"),
        );
        self.words_as_names.push(word);
        self.advance();
        Ok(Name {
            text: word.to_string(),
            range,
        })
    }

    /// Whether a word stands at the index that is neither a name nor a value.
    fn starts_taken_word(&self, index: usize) -> bool {
        !matches!(
            self.kind_at(index),
            TokenKind::Identifier | TokenKind::True | TokenKind::False
        ) && self
            .token_text(index)
            .starts_with(|first: char| first.is_ascii_alphabetic())
    }

    fn names_variable(&self, index: usize) -> bool {
        self.kind_at(index) != TokenKind::Identifier
            && self.words_as_names.contains(&self.token_text(index))
    }

    /// Whether the current word stands for a variable where a value is expected.
    fn is_word_as_value(&self) -> bool {
        let following = self.next + 1;
        self.names_variable(self.next)
            && (self.kind_at(following) == TokenKind::Minus || !self.starts_expression(following))
            && self.kind_at(following) != TokenKind::LeftBrace
    }

    /// Whether the current word stands for a variable at the start of a statement. Where the word
    /// could have its own meaning, it has it.
    fn is_word_as_target(&self) -> bool {
        let following = self.kind_at(self.next + 1);
        let changes = following == TokenKind::Assign
            || statements::compound_operator(following).is_some()
            || (statements::step_operator(following).is_some()
                && !self.starts_expression(self.next + 2));
        self.names_variable(self.next) && changes
    }

    /// The first token of a new line where the semicolon is missing is not a mistake by itself.
    fn expect_semicolon(&mut self) -> Parsed<()> {
        const REASON: &str = "every statement except a block ends with `;`";
        let starts_new_line =
            self.text[self.previous_range().end..self.range().start].contains('\n');
        let can_follow_statement = !matches!(
            self.kind(),
            TokenKind::Semicolon
                | TokenKind::EndOfFile
                | TokenKind::UnsupportedSymbol
                | TokenKind::Question
        ) && !self.is_after_invalid_token();
        if can_follow_statement && (starts_new_line || self.kind() == TokenKind::RightBrace) {
            let place = self.previous_range().end_point();
            let message = "expected `;` at the end of the statement";
            self.diagnostics.push(
                Diagnostic::new(DiagnosticCode::UnexpectedToken, place, message, REASON)
                    .with_edit(place, ";"),
            );
            return Ok(());
        }
        self.expect(TokenKind::Semicolon, "`;`", REASON)
    }

    fn report(
        &mut self,
        code: DiagnosticCode,
        range: SourceRange,
        message: impl Into<String>,
        reason: impl Into<String>,
    ) -> &mut Diagnostic {
        self.reported_token = Some(self.next);
        self.diagnostics
            .push(Diagnostic::new(code, range, message, reason));
        let last = self.diagnostics.len() - 1;
        &mut self.diagnostics[last]
    }

    fn is_after_invalid_token(&self) -> bool {
        let is_invalid = |index: usize| {
            matches!(
                self.kind_at(index),
                TokenKind::InvalidLiteral | TokenKind::InvalidCharacter
            )
        };
        is_invalid(self.next) || (self.next > 0 && is_invalid(self.next - 1))
    }

    /// Reports the current token, unless it is a consequence of a mistake that is already reported.
    fn unexpected(&mut self, expected: &str, reason: &str) -> Reported {
        if self.is_after_invalid_token() || self.reported_token == Some(self.next) {
            self.reported_token = Some(self.next);
            return Reported;
        }
        let text = self.token_text(self.next);
        let range = self.range();
        let (code, message, reason) = match self.kind() {
            TokenKind::ReservedWord => (
                DiagnosticCode::NotSupportedYet,
                format!("`{text}` is not supported yet"),
                "the word is reserved for a later version of Nerez",
            ),
            TokenKind::UnsupportedSymbol => (
                DiagnosticCode::NotSupportedYet,
                format!("`{text}` is not supported yet"),
                reason_of_unsupported_symbol(text),
            ),
            TokenKind::StringLiteral => (
                DiagnosticCode::NotSupportedYet,
                "a string as a value is not supported yet".to_string(),
                "a string can only name a test in this version",
            ),
            TokenKind::Question if self.starts_expression(self.next + 1) => (
                DiagnosticCode::NotInNerez,
                "Nerez has no `?:`".to_string(),
                "write `if` and `else`",
            ),
            TokenKind::Question => (
                DiagnosticCode::NotSupportedYet,
                "`?` is not supported yet".to_string(),
                "errors come in a later version of Nerez",
            ),
            TokenKind::CppWord => (
                DiagnosticCode::NotInNerez,
                format!("Nerez has no `{text}`"),
                reason_of_cpp_word(text),
            ),
            TokenKind::EndOfFile => (
                DiagnosticCode::UnexpectedToken,
                format!("expected {expected}, found the end of the file"),
                reason,
            ),
            _ => (
                DiagnosticCode::UnexpectedToken,
                format!("expected {expected}, found `{text}`"),
                reason,
            ),
        };
        self.report(code, range, message, reason);
        Reported
    }

    fn nested<T>(&mut self, parse: impl FnOnce(&mut Self) -> Parsed<T>) -> Parsed<T> {
        if self.depth == NESTING_LIMIT {
            let range = self.range();
            self.report(
                DiagnosticCode::NestingTooDeep,
                range,
                format!("nested deeper than {NESTING_LIMIT} levels"),
                "statements and expressions have a limit of nesting; move a part to a function",
            );
            return Err(Reported);
        }
        self.depth += 1;
        let parsed = parse(self);
        self.depth -= 1;
        parsed
    }

    /// Reads a type. What Nerez does not have is reported and stands for the closest type it has.
    fn parse_type(&mut self) -> Parsed<TypeName> {
        self.refuse_const();
        let start = self.range();
        let word = self.token_text(self.next);
        let kind = match self.kind() {
            TokenKind::Void => TypeNameKind::Void,
            TokenKind::Auto => TypeNameKind::Auto,
            TokenKind::Identifier => match cpp_type(word) {
                Some(_) => return Ok(self.parse_cpp_type()),
                None => TypeNameKind::Unknown(word.to_string()),
            },
            TokenKind::ReservedWord if is_reserved_type(word) => {
                self.unexpected("a type", "");
                self.advance();
                self.skip_type_arguments();
                return Ok(TypeName {
                    kind: TypeNameKind::Invalid,
                    range: start.to(self.previous_range()),
                });
            }
            kind => match value_type(kind) {
                Some(value_type) => TypeNameKind::Value(value_type),
                None => {
                    return Err(self.unexpected("a type", "a type stands in front of every name"));
                }
            },
        };
        self.advance();
        self.refuse_const();
        Ok(TypeName { kind, range: start })
    }

    /// Reads a type such as `double` or `unsigned long long int`.
    fn parse_cpp_type(&mut self) -> TypeName {
        let start = self.next;
        self.advance();
        if matches!(
            self.token_text(start),
            "long" | "short" | "signed" | "unsigned"
        ) {
            while self.kind() == TokenKind::Int
                || matches!(
                    self.token_text(self.next),
                    "long" | "short" | "signed" | "unsigned" | "char" | "double"
                )
            {
                self.advance();
            }
        }
        let range = self.tokens[start].range.to(self.previous_range());
        let words = &self.text[range.start..range.end];
        let value_type = cpp_type(self.token_text(self.next - 1)).unwrap_or(ValueType::Int);
        self.diagnostics.push(
            Diagnostic::new(
                DiagnosticCode::UnknownType,
                range,
                format!("Nerez has no type `{words}`"),
                "numbers are `int` (64 bits, signed), `byte` and `float` (64 bits)",
            )
            .with_edit(range, value_type.to_string()),
        );
        TypeName {
            kind: TypeNameKind::Value(value_type),
            range,
        }
    }

    fn skip_type_arguments(&mut self) {
        if self.kind() != TokenKind::Less {
            return;
        }
        let mut open = 0_usize;
        loop {
            match self.kind() {
                TokenKind::Less => open += 1,
                TokenKind::Greater => open = open.saturating_sub(1),
                TokenKind::UnsupportedSymbol if self.token_text(self.next) == ">>" => {
                    open = open.saturating_sub(2);
                }
                TokenKind::Semicolon
                | TokenKind::LeftBrace
                | TokenKind::RightBrace
                | TokenKind::EndOfFile => return,
                _ => {}
            }
            self.advance();
            if open == 0 {
                return;
            }
        }
    }

    fn refuse_const(&mut self) {
        while self.kind() == TokenKind::Const {
            let word = self.token_text(self.next);
            let range = self.range();
            let mut deleted = range;
            self.advance();
            if self.text[range.end..self.range().start].trim().is_empty() {
                deleted.end = self.range().start;
            }
            self.diagnostics.push(
                Diagnostic::new(
                    DiagnosticCode::NotInNerez,
                    range,
                    format!("Nerez has no `{word}`"),
                    "a variable cannot be changed unless it is `mut`",
                )
                .with_edit(deleted, ""),
            );
        }
    }

    /// Reports `&` and `*` behind a type. Reading through `const int&` is what a parameter does
    /// anyway, so there the mark can be deleted.
    fn refuse_reference(&mut self, is_parameter: bool) {
        while matches!(self.kind(), TokenKind::Star | TokenKind::AndAnd)
            || (self.kind() == TokenKind::UnsupportedSymbol && self.token_text(self.next) == "&")
        {
            let mark = self.token_text(self.next);
            let range = self.range();
            let mut diagnostic = Diagnostic::new(
                DiagnosticCode::NotInNerez,
                range,
                format!("Nerez has no type with `{mark}`"),
                "there are no pointers and no references; a parameter is a value that can be read",
            );
            if is_parameter && mark == "&" {
                diagnostic = diagnostic.with_edit(range, "");
            }
            self.diagnostics.push(diagnostic);
            self.advance();
        }
    }

    /// Whether `type name(` stands at the index.
    fn starts_header(&self, index: usize) -> bool {
        let is_type = match self.kind_at(index) {
            TokenKind::Identifier | TokenKind::Void | TokenKind::Auto => true,
            TokenKind::ReservedWord => is_reserved_type(self.token_text(index)),
            kind => value_type(kind).is_some(),
        };
        is_type
            && self.kind_at(index + 1) == TokenKind::Identifier
            && self.kind_at(index + 2) == TokenKind::LeftParenthesis
    }

    /// Whether `type name(...) {` stands at the index.
    fn starts_function(&self, index: usize) -> bool {
        self.starts_header(index)
            && self
                .closing_parenthesis(index + 2, false)
                .is_some_and(|closing| {
                    self.kind_at(closing + 1) == TokenKind::LeftBrace
                        || self.token_text(closing + 1) == "fails"
                })
    }

    fn starts_item(&self, index: usize) -> bool {
        self.starts_test(index) || self.starts_function(index)
    }

    fn starts_test(&self, index: usize) -> bool {
        let has_name = matches!(
            self.kind_at(index + 1),
            TokenKind::StringLiteral | TokenKind::InvalidLiteral
        );
        self.kind_at(index) == TokenKind::Test && (has_name || !self.names_variable(index))
    }

    fn closing_parenthesis(&self, opening: usize, allows_semicolons: bool) -> Option<usize> {
        let mut open = 0_usize;
        for (index, token) in self.tokens.iter().enumerate().skip(opening) {
            match token.kind {
                TokenKind::LeftParenthesis => open += 1,
                TokenKind::RightParenthesis => {
                    open -= 1;
                    if open == 0 {
                        return Some(index);
                    }
                }
                TokenKind::Semicolon if allows_semicolons => {}
                TokenKind::Semicolon | TokenKind::LeftBrace | TokenKind::RightBrace => return None,
                _ => {}
            }
        }
        None
    }

    /// Skips from `{` behind its `}`.
    fn skip_braces(&mut self) {
        let mut open = 0_usize;
        loop {
            match self.kind() {
                TokenKind::LeftBrace => open += 1,
                TokenKind::RightBrace => open -= 1,
                TokenKind::EndOfFile => return,
                _ => {}
            }
            self.advance();
            if open == 0 {
                return;
            }
        }
    }

    fn names_between(&self, start: usize, end: usize) -> impl Iterator<Item = String> {
        (start..end)
            .filter(|index| {
                self.kind_at(*index) == TokenKind::Identifier || self.names_variable(*index)
            })
            .map(|index| self.token_text(index).to_string())
    }

    fn remember_skipped(&mut self, start: usize) {
        let names: Vec<String> = self.names_between(start, self.next).collect();
        self.skipped_names.extend(names);
        self.may_have_skipped_return |=
            (start..self.next).any(|index| self.kind_at(index) == TokenKind::Return);
    }
}

fn value_type(kind: TokenKind) -> Option<ValueType> {
    match kind {
        TokenKind::Bool => Some(ValueType::Bool),
        TokenKind::Int => Some(ValueType::Int),
        TokenKind::Byte => Some(ValueType::Byte),
        TokenKind::Float => Some(ValueType::Float),
        _ => None,
    }
}

fn is_reserved_type(word: &str) -> bool {
    matches!(word, "string" | "vector" | "map" | "optional" | "view")
}

/// The type that replaces a type of C++.
pub(crate) fn cpp_type(word: &str) -> Option<ValueType> {
    match word {
        "double" => Some(ValueType::Float),
        "char" | "uint8_t" => Some(ValueType::Byte),
        "long" | "short" | "signed" | "unsigned" | "size_t" | "ptrdiff_t" | "int8_t"
        | "int16_t" | "int32_t" | "int64_t" | "uint16_t" | "uint32_t" | "uint64_t" => {
            Some(ValueType::Int)
        }
        _ => None,
    }
}

fn reason_of_unsupported_symbol(symbol: &str) -> &'static str {
    match symbol {
        "." => "there are no types with fields or methods in this version",
        "[" | "]" => "there are no containers in this version",
        "::" => "there are no named scopes in this version",
        ":" => "it belongs to `for` over a container, which this version does not have",
        _ => "bit operators come in a later version of Nerez",
    }
}

fn reason_of_cpp_word(word: &str) -> &'static str {
    match word {
        "case" | "default" | "switch" => "write `if` and `else if`",
        "do" => "write `while (true)` with `break`",
        "goto" => "write a loop or a function",
        "catch" | "throw" | "try" => "there are no exceptions",
        "delete" | "new" | "nullptr" => "there are no pointers and no null references",
        "class" | "this" | "union" => "data comes with `struct` and `enum` in a later version",
        "extern" | "namespace" | "using" => {
            "all files of a program share one namespace and need no declarations"
        }
        "static" => "there are no variables outside functions and none that outlive a call",
        "static_cast" => "a conversion is written as `int(value)`",
        _ => "there are no types defined by the program in this version",
    }
}
