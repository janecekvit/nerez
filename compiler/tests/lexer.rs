use nerez::diagnostics::DiagnosticCode;
use nerez::lexer::{Lexed, TokenKind, decode_string, lex};
use nerez::source::FileIndex;

fn lex_text(text: &str) -> Lexed {
    lex(FileIndex(0), text)
}

fn kinds(text: &str) -> Vec<TokenKind> {
    let lexed = lex_text(text);
    assert!(lexed.diagnostics.is_empty(), "{:?}", lexed.diagnostics);
    lexed.tokens.iter().map(|token| token.kind).collect()
}

/// The only diagnostic as its code and the text it points at, with its edit.
fn refusal(text: &str) -> (DiagnosticCode, &str, Option<String>) {
    let lexed = lex_text(text);
    assert_eq!(lexed.diagnostics.len(), 1, "{:?}", lexed.diagnostics);
    let diagnostic = &lexed.diagnostics[0];
    let replacement = diagnostic.edits.first().map(|edit| {
        assert_eq!(edit.range, diagnostic.range);
        edit.replacement.clone()
    });
    let place = &text[diagnostic.range.start..diagnostic.range.end];
    (diagnostic.code, place, replacement)
}

#[test]
fn words_and_symbols_become_tokens() {
    assert_eq!(
        kinds("mut int total = f(a) + 1;"),
        [
            TokenKind::Mut,
            TokenKind::Int,
            TokenKind::Identifier,
            TokenKind::Assign,
            TokenKind::Identifier,
            TokenKind::LeftParenthesis,
            TokenKind::Identifier,
            TokenKind::RightParenthesis,
            TokenKind::Plus,
            TokenKind::IntegerLiteral(1),
            TokenKind::Semicolon,
            TokenKind::EndOfFile,
        ]
    );
}

#[test]
fn the_longest_symbol_wins() {
    assert_eq!(
        kinds("++ += + && <= << <<= - -- !="),
        [
            TokenKind::Increment,
            TokenKind::PlusAssign,
            TokenKind::Plus,
            TokenKind::AndAnd,
            TokenKind::LessOrEqual,
            TokenKind::UnsupportedSymbol,
            TokenKind::UnsupportedSymbol,
            TokenKind::Minus,
            TokenKind::Decrement,
            TokenKind::NotEqual,
            TokenKind::EndOfFile,
        ]
    );
}

#[test]
fn reserved_words_and_words_of_cpp_are_told_apart() {
    assert_eq!(
        kinds("struct view const constexpr class structure"),
        [
            TokenKind::ReservedWord,
            TokenKind::ReservedWord,
            TokenKind::Const,
            TokenKind::Const,
            TokenKind::CppWord,
            TokenKind::Identifier,
            TokenKind::EndOfFile,
        ]
    );
}

#[test]
fn comments_and_line_ends_are_skipped() {
    let lexed = lex_text("\u{feff}// one\r\nint /* two\r\n * three */ x");

    assert!(lexed.diagnostics.is_empty());
    let places: Vec<_> = lexed
        .tokens
        .iter()
        .map(|token| (token.kind, token.range.start))
        .collect();
    assert_eq!(
        places,
        [
            (TokenKind::Int, 11),
            (TokenKind::Identifier, 35),
            (TokenKind::EndOfFile, 36)
        ]
    );
}

#[test]
fn numbers_have_their_value() {
    let literals = [
        ("0", 0),
        ("1'000'000", 1_000_000),
        ("0xFf'0a", 0xff0a),
        ("0b1010'0001", 0b1010_0001),
        ("9223372036854775807", i64::MAX.unsigned_abs()),
        ("9223372036854775808", i64::MIN.unsigned_abs()),
    ];
    for (text, value) in literals {
        assert_eq!(kinds(text)[0], TokenKind::IntegerLiteral(value), "{text}");
    }
    let literals = [
        ("0.5", 0.5),
        ("1'000.25", 1000.25),
        ("1.5e3", 1500.0),
        ("25.0E-1", 2.5),
        ("1.0e+2", 100.0),
    ];
    for (text, value) in literals {
        assert_eq!(kinds(text)[0], TokenKind::FloatLiteral(value), "{text}");
    }
}

#[test]
fn malformed_numbers_are_refused_with_an_edit_where_the_meaning_is_clear() {
    let numbers = [
        ("010", None),
        ("010.5", None),
        ("0x", None),
        ("0b12", None),
        ("0xFG", None),
        ("1''0", None),
        ("12abc", None),
        ("1.2.3", None),
        ("1č", None),
        (".5", Some("0.5")),
        ("5.", Some("5.0")),
        ("1e5", Some("1.0e5")),
        ("1.e5", Some("1.0e5")),
        ("1.5f", Some("1.5")),
        ("2.f", Some("2.0")),
        ("2f", Some("2.0")),
        ("10L", Some("10")),
        ("10ull", Some("10")),
        ("0X1F", Some("0x1F")),
        ("0B11", Some("0b11")),
    ];
    for (text, replacement) in numbers {
        assert_eq!(
            refusal(text),
            (
                DiagnosticCode::MalformedNumber,
                text,
                replacement.map(str::to_string)
            )
        );
        assert_eq!(lex_text(text).tokens[0].kind, TokenKind::InvalidLiteral);
    }
}

#[test]
fn numbers_that_fit_no_type_are_refused() {
    for text in [
        "9223372036854775809",
        "0xFFFFFFFFFFFFFFFF",
        "99999999999999999999999999",
        "1.0e999",
    ] {
        assert_eq!(refusal(text), (DiagnosticCode::NumberTooLarge, text, None));
    }
}

#[test]
fn strings_are_decoded() {
    assert_eq!(kinds(r#""a \"b\"""#)[0], TokenKind::StringLiteral);
    assert_eq!(
        decode_string(r#""a \"b\" \\ \n \t žluť""#),
        "a \"b\" \\ \n \t žluť"
    );
}

#[test]
fn broken_text_is_refused_once_at_its_place() {
    let texts = [
        ("/* never", DiagnosticCode::UnfinishedComment, "/*"),
        (
            "\"abc {\r\nint",
            DiagnosticCode::UnfinishedString,
            "\"abc {",
        ),
        ("\"abc\\", DiagnosticCode::UnfinishedString, "\"abc\\"),
        (r#""a\qb""#, DiagnosticCode::UnknownEscape, r"\q"),
        ("int délka", DiagnosticCode::UnexpectedCharacter, "délka"),
        ("a @@ b", DiagnosticCode::UnexpectedCharacter, "@@"),
        ("a\u{a0}b", DiagnosticCode::UnexpectedCharacter, "\u{a0}"),
        ("'", DiagnosticCode::UnexpectedCharacter, "'"),
        ("'a'", DiagnosticCode::NotInNerez, "'a'"),
        (r"'\''", DiagnosticCode::NotInNerez, r"'\''"),
        (
            "#include <a>\r\nint",
            DiagnosticCode::NotInNerez,
            "#include <a>",
        ),
    ];
    for (text, code, place) in texts {
        assert_eq!(refusal(text), (code, place, None));
    }
}

#[test]
fn a_name_with_other_letters_stays_a_name() {
    assert_eq!(lex_text("délka").tokens[0].kind, TokenKind::Identifier);
}

#[test]
fn an_unfinished_comment_marks_the_end_of_the_file_as_reported() {
    let kinds: Vec<_> = lex_text("{ /*")
        .tokens
        .iter()
        .map(|token| token.kind)
        .collect();

    assert_eq!(
        kinds,
        [
            TokenKind::LeftBrace,
            TokenKind::InvalidCharacter,
            TokenKind::EndOfFile
        ]
    );
}
