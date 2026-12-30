//! Text to tokens.
//!
//! What cannot be a token is reported here and becomes an invalid token, so that the parser knows
//! that the mistake is already reported.

use crate::diagnostics::{Diagnostic, DiagnosticCode};
use crate::source::{FileIndex, SourceRange};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TokenKind {
    Identifier,
    IntegerLiteral(u64),
    FloatLiteral(f64),
    StringLiteral,
    InvalidLiteral,
    InvalidCharacter,
    EndOfFile,
    ReservedWord,
    UnsupportedSymbol,
    CppWord,

    Assert,
    Auto,
    Bool,
    Break,
    Byte,
    Const,
    Continue,
    Else,
    False,
    Float,
    For,
    If,
    Int,
    Mut,
    Return,
    Test,
    True,
    Void,
    While,

    LeftParenthesis,
    RightParenthesis,
    LeftBrace,
    RightBrace,
    Semicolon,
    Comma,
    Question,
    Assign,
    PlusAssign,
    MinusAssign,
    StarAssign,
    SlashAssign,
    PercentAssign,
    Increment,
    Decrement,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Equal,
    NotEqual,
    Less,
    LessOrEqual,
    Greater,
    GreaterOrEqual,
    AndAnd,
    OrOr,
    Not,
}

const WORDS: &[(&str, TokenKind)] = &[
    ("assert", TokenKind::Assert),
    ("auto", TokenKind::Auto),
    ("bool", TokenKind::Bool),
    ("break", TokenKind::Break),
    ("byte", TokenKind::Byte),
    ("const", TokenKind::Const),
    ("constexpr", TokenKind::Const),
    ("continue", TokenKind::Continue),
    ("else", TokenKind::Else),
    ("false", TokenKind::False),
    ("float", TokenKind::Float),
    ("for", TokenKind::For),
    ("if", TokenKind::If),
    ("int", TokenKind::Int),
    ("mut", TokenKind::Mut),
    ("return", TokenKind::Return),
    ("test", TokenKind::Test),
    ("true", TokenKind::True),
    ("void", TokenKind::Void),
    ("while", TokenKind::While),
];

const RESERVED_WORDS: &[&str] = &[
    "enum", "fails", "map", "match", "move", "optional", "print", "string", "struct", "vector",
    "view",
];

const CPP_WORDS: &[&str] = &[
    "case",
    "catch",
    "class",
    "default",
    "delete",
    "do",
    "extern",
    "goto",
    "namespace",
    "new",
    "nullptr",
    "static",
    "static_cast",
    "switch",
    "template",
    "this",
    "throw",
    "try",
    "typedef",
    "typename",
    "union",
    "using",
];

/// Longer symbols stand before their beginnings.
const SYMBOLS: &[(&str, TokenKind)] = &[
    ("<<=", TokenKind::UnsupportedSymbol),
    (">>=", TokenKind::UnsupportedSymbol),
    ("<<", TokenKind::UnsupportedSymbol),
    (">>", TokenKind::UnsupportedSymbol),
    ("&=", TokenKind::UnsupportedSymbol),
    ("|=", TokenKind::UnsupportedSymbol),
    ("^=", TokenKind::UnsupportedSymbol),
    ("::", TokenKind::UnsupportedSymbol),
    ("++", TokenKind::Increment),
    ("--", TokenKind::Decrement),
    ("+=", TokenKind::PlusAssign),
    ("-=", TokenKind::MinusAssign),
    ("*=", TokenKind::StarAssign),
    ("/=", TokenKind::SlashAssign),
    ("%=", TokenKind::PercentAssign),
    ("==", TokenKind::Equal),
    ("!=", TokenKind::NotEqual),
    ("<=", TokenKind::LessOrEqual),
    (">=", TokenKind::GreaterOrEqual),
    ("&&", TokenKind::AndAnd),
    ("||", TokenKind::OrOr),
    ("(", TokenKind::LeftParenthesis),
    (")", TokenKind::RightParenthesis),
    ("{", TokenKind::LeftBrace),
    ("}", TokenKind::RightBrace),
    (";", TokenKind::Semicolon),
    (",", TokenKind::Comma),
    ("?", TokenKind::Question),
    ("=", TokenKind::Assign),
    ("+", TokenKind::Plus),
    ("-", TokenKind::Minus),
    ("*", TokenKind::Star),
    ("/", TokenKind::Slash),
    ("%", TokenKind::Percent),
    ("<", TokenKind::Less),
    (">", TokenKind::Greater),
    ("!", TokenKind::Not),
    ("&", TokenKind::UnsupportedSymbol),
    ("|", TokenKind::UnsupportedSymbol),
    ("^", TokenKind::UnsupportedSymbol),
    ("~", TokenKind::UnsupportedSymbol),
    ("[", TokenKind::UnsupportedSymbol),
    ("]", TokenKind::UnsupportedSymbol),
    (".", TokenKind::UnsupportedSymbol),
    (":", TokenKind::UnsupportedSymbol),
];

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub kind: TokenKind,
    pub range: SourceRange,
}

/// The tokens always end with `EndOfFile`.
pub struct Lexed {
    pub tokens: Vec<Token>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn lex(file: FileIndex, text: &str) -> Lexed {
    let mut lexer = Lexer {
        file,
        text,
        offset: 0,
        tokens: Vec::new(),
        diagnostics: Vec::new(),
    };
    if text.starts_with('\u{feff}') {
        lexer.offset = '\u{feff}'.len_utf8();
    }
    while let Some(character) = lexer.rest().chars().next() {
        lexer.lex_next(character);
    }
    lexer.push(TokenKind::EndOfFile, text.len());
    Lexed {
        tokens: lexer.tokens,
        diagnostics: lexer.diagnostics,
    }
}

/// The value of a string literal with its quotes. An unknown escape stands for its character.
pub fn decode_string(literal: &str) -> String {
    let mut value = String::new();
    let mut characters = literal[1..literal.len() - 1].chars();
    while let Some(character) = characters.next() {
        let decoded = match character {
            '\\' => match characters.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some(other) => other,
                None => character,
            },
            other => other,
        };
        value.push(decoded);
    }
    value
}

struct Lexer<'source> {
    file: FileIndex,
    text: &'source str,
    offset: usize,
    tokens: Vec<Token>,
    diagnostics: Vec<Diagnostic>,
}

impl<'source> Lexer<'source> {
    fn rest(&self) -> &'source str {
        &self.text[self.offset..]
    }

    fn range(&self, start: usize, end: usize) -> SourceRange {
        SourceRange {
            file: self.file,
            start,
            end,
        }
    }

    fn push(&mut self, kind: TokenKind, end: usize) {
        let range = self.range(self.offset, end);
        self.tokens.push(Token { kind, range });
        self.offset = end;
    }

    fn report(&mut self, code: DiagnosticCode, end: usize, message: String, reason: &str) {
        let range = self.range(self.offset, end);
        self.diagnostics
            .push(Diagnostic::new(code, range, message, reason));
    }

    fn lex_next(&mut self, character: char) {
        let rest = self.rest();
        let next_is_digit =
            rest[character.len_utf8()..].starts_with(|next: char| next.is_ascii_digit());
        if matches!(character, ' ' | '\t' | '\r' | '\n') {
            self.offset += 1;
        } else if rest.starts_with("//") {
            self.offset += length_of_line(rest);
        } else if rest.starts_with("/*") {
            self.lex_block_comment();
        } else if character.is_ascii_digit() || (character == '.' && next_is_digit) {
            self.lex_number();
        } else if is_word_character(character) {
            self.lex_word();
        } else if character == '"' {
            self.lex_string();
        } else if character == '\'' {
            self.lex_character_literal();
        } else if character == '#' {
            let end = self.offset + length_of_line(rest);
            self.report(
                DiagnosticCode::NotInNerez,
                end,
                "Nerez has no preprocessor".to_string(),
                "all `.nz` files under the directory are one program, without includes and macros",
            );
            self.offset = end;
        } else if let Some((symbol, kind)) =
            SYMBOLS.iter().find(|(symbol, _)| rest.starts_with(symbol))
        {
            self.push(*kind, self.offset + symbol.len());
        } else {
            self.lex_unexpected(character);
        }
    }

    fn lex_block_comment(&mut self) {
        match self.rest()[2..].find("*/") {
            Some(length) => self.offset += length + 4,
            None => {
                self.report(
                    DiagnosticCode::UnfinishedComment,
                    self.offset + 2,
                    "the comment has no end".to_string(),
                    "a comment that starts with `/*` ends with the next `*/`",
                );
                self.push(TokenKind::InvalidCharacter, self.text.len());
            }
        }
    }

    fn lex_word(&mut self) {
        let word = leading_word(self.rest());
        let end = self.offset + word.len();
        if !word.is_ascii() {
            self.report(
                DiagnosticCode::UnexpectedCharacter,
                end,
                format!("the name `{word}` has other than ASCII letters"),
                "a name consists of the letters a to z and A to Z, digits and `_`",
            );
        }
        let kind = if let Some((_, kind)) = WORDS.iter().find(|(text, _)| *text == word) {
            *kind
        } else if RESERVED_WORDS.contains(&word) {
            TokenKind::ReservedWord
        } else if CPP_WORDS.contains(&word) {
            TokenKind::CppWord
        } else {
            TokenKind::Identifier
        };
        self.push(kind, end);
    }

    fn lex_number(&mut self) {
        let literal = leading_number(self.rest());
        let end = self.offset + literal.len();
        let kind = match parse_number(literal) {
            Some(TokenKind::InvalidLiteral) => {
                self.report(
                    DiagnosticCode::NumberTooLarge,
                    end,
                    format!("the number `{literal}` is too large"),
                    "an `int` is at most 9223372036854775807 and a `float` about 1.8e308",
                );
                TokenKind::InvalidLiteral
            }
            Some(kind) => kind,
            None => {
                let range = self.range(self.offset, end);
                let mut diagnostic = Diagnostic::new(
                    DiagnosticCode::MalformedNumber,
                    range,
                    format!("`{literal}` is not a number"),
                    reason_of_malformed_number(literal),
                );
                if let Some(repaired) = repair_number(literal) {
                    diagnostic = diagnostic.with_edit(range, repaired);
                }
                self.diagnostics.push(diagnostic);
                TokenKind::InvalidLiteral
            }
        };
        self.push(kind, end);
    }

    fn lex_string(&mut self) {
        let line = &self.rest()[..length_of_line(self.rest())];
        let Some(length) = length_of_quoted(line, '"') else {
            let end = self.offset + line.len();
            self.report(
                DiagnosticCode::UnfinishedString,
                end,
                "the string has no end".to_string(),
                "a string ends with `\"` on the line where it starts",
            );
            self.push(TokenKind::InvalidLiteral, end);
            return;
        };
        let mut characters = line[..length - 1].char_indices().skip(1);
        while let Some((index, character)) = characters.next() {
            if character != '\\' {
                continue;
            }
            if let Some((_, escaped)) = characters.next()
                && !matches!(escaped, '"' | '\\' | 'n' | 't')
            {
                let start = self.offset + index;
                let range = self.range(start, start + 1 + escaped.len_utf8());
                self.diagnostics.push(Diagnostic::new(
                    DiagnosticCode::UnknownEscape,
                    range,
                    format!("unknown escape `\\{}`", escaped.escape_debug()),
                    "a string knows the escapes `\\\"`, `\\\\`, `\\n` and `\\t`",
                ));
            }
        }
        self.push(TokenKind::StringLiteral, self.offset + length);
    }

    fn lex_character_literal(&mut self) {
        let line = &self.rest()[..length_of_line(self.rest())];
        let Some(length) = length_of_quoted(line, '\'') else {
            self.lex_unexpected('\'');
            return;
        };
        let end = self.offset + length;
        self.report(
            DiagnosticCode::NotInNerez,
            end,
            "Nerez has no character literals".to_string(),
            "write the value of the `byte` as a number",
        );
        self.push(TokenKind::InvalidLiteral, end);
    }

    fn lex_unexpected(&mut self, character: char) {
        let rest = self.rest();
        let length = rest.len() - rest.trim_start_matches(character).len();
        let end = self.offset + length;
        self.report(
            DiagnosticCode::UnexpectedCharacter,
            end,
            format!(
                "unexpected character `{}` (U+{:04X})",
                character.escape_debug(),
                u32::from(character)
            ),
            "it has no meaning outside a string or a comment",
        );
        self.push(TokenKind::InvalidCharacter, end);
    }
}

fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn length_of_line(text: &str) -> usize {
    let line = text.split_once('\n').map_or(text, |(line, _)| line);
    line.strip_suffix('\r').unwrap_or(line).len()
}

fn leading_word(text: &str) -> &str {
    let end = text
        .find(|character| !is_word_character(character))
        .unwrap_or(text.len());
    &text[..end]
}

/// The length up to and with the closing quote, when there is one.
fn length_of_quoted(line: &str, quote: char) -> Option<usize> {
    let mut characters = line.char_indices().skip(1);
    while let Some((index, character)) = characters.next() {
        if character == quote {
            return Some(index + quote.len_utf8());
        }
        if character == '\\' {
            characters.next();
        }
    }
    None
}

/// Everything that belongs to a number that starts here, also when it is malformed.
fn leading_number(text: &str) -> &str {
    let is_decimal = !has_radix_prefix(text);
    let mut previous = ' ';
    let mut characters = text.char_indices().peekable();
    while let Some((index, character)) = characters.next() {
        let next_continues = characters
            .peek()
            .is_some_and(|(_, next)| is_word_character(*next) || *next == '\'');
        let continues = is_word_character(character)
            || character == '.'
            || (character == '\'' && next_continues)
            || (matches!(character, '+' | '-') && matches!(previous, 'e' | 'E') && is_decimal);
        if !continues {
            return &text[..index];
        }
        previous = character;
    }
    text
}

fn has_radix_prefix(literal: &str) -> bool {
    ["0x", "0X", "0b", "0B"]
        .iter()
        .any(|prefix| literal.starts_with(prefix))
}

/// `None` for a malformed number and `InvalidLiteral` for one that fits no type.
fn parse_number(literal: &str) -> Option<TokenKind> {
    let (digits, radix) = if let Some(digits) = literal.strip_prefix("0x") {
        (digits, 16)
    } else if let Some(digits) = literal.strip_prefix("0b") {
        (digits, 2)
    } else {
        (literal, 10)
    };
    if are_digits(digits, radix) {
        if radix == 10 && has_leading_zero(digits) {
            return None;
        }
        let value = u64::from_str_radix(&digits.replace('\'', ""), radix);
        return Some(match value {
            Ok(value) if value <= i64::MIN.unsigned_abs() => TokenKind::IntegerLiteral(value),
            _ => TokenKind::InvalidLiteral,
        });
    }
    let (whole, rest) = literal.split_once('.')?;
    let (fraction, exponent) = match rest.split_once(['e', 'E']) {
        Some((fraction, exponent)) => (fraction, exponent),
        None => (rest, "0"),
    };
    let exponent_digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
    let is_float = are_digits(whole, 10)
        && !has_leading_zero(whole)
        && are_digits(fraction, 10)
        && are_digits(exponent_digits, 10);
    if !is_float {
        return None;
    }
    let value: f64 = literal.replace('\'', "").parse().ok()?;
    Some(if value.is_finite() {
        TokenKind::FloatLiteral(value)
    } else {
        TokenKind::InvalidLiteral
    })
}

fn are_digits(text: &str, radix: u32) -> bool {
    text.split('\'')
        .all(|group| !group.is_empty() && group.chars().all(|digit| digit.is_digit(radix)))
}

fn has_leading_zero(digits: &str) -> bool {
    digits.len() > 1 && digits.starts_with('0')
}

fn reason_of_malformed_number(literal: &str) -> &'static str {
    let whole = literal.split('.').next().unwrap_or(literal);
    if are_digits(whole, 10) && has_leading_zero(whole) {
        "a leading zero means an octal number in C++, so Nerez does not allow it"
    } else {
        "a number is decimal, `0x` or `0b`, has no suffix, and a `float` has digits on both sides \
         of the dot"
    }
}

/// Rewrites a number that C++ accepts and Nerez does not.
fn repair_number(literal: &str) -> Option<String> {
    let mut repaired = literal.replacen("0X", "0x", 1).replacen("0B", "0b", 1);
    if has_radix_prefix(&repaired) {
        repaired.truncate(repaired.trim_end_matches(['u', 'U', 'l', 'L']).len());
    } else {
        let without_suffix = repaired.trim_end_matches(['u', 'U', 'l', 'L', 'f', 'F']);
        let is_float = repaired.ends_with(['f', 'F']) || repaired.contains(['.', 'e', 'E']);
        let (mantissa, exponent) = match without_suffix.find(['e', 'E']) {
            Some(index) => without_suffix.split_at(index),
            None => (without_suffix, ""),
        };
        let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let or_zero = |digits: &str| if digits.is_empty() { "0" } else { digits }.to_string();
        repaired = if is_float {
            format!("{}.{}{exponent}", or_zero(whole), or_zero(fraction))
        } else {
            without_suffix.to_string()
        };
    }
    match parse_number(&repaired)? {
        TokenKind::InvalidLiteral => None,
        _ => Some(repaired),
    }
}
