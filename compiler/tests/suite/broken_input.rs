//! Whatever the text is, the compiler answers with diagnostics that point into it.

use crate::common::programs;
use nerez::diagnostics::DiagnosticCode;
use nerez::interpreter::run;
use nerez::lexer::lex;
use nerez::source::{FileIndex, SourceFile, SourceSet};
use nerez::{CompileError, compile, on_compiler_stack};

const STEP_LIMIT: u64 = 2_000;

/// Compiles and runs a text, and gives the number of mistakes in its syntax.
fn answer(text: &str) -> usize {
    let sources = SourceSet::from_files(vec![SourceFile::new("a.nz", text)]);
    match compile(&sources) {
        Ok(program) => {
            for test in &program.tests {
                let _ = run(&program, test.function, &[], STEP_LIMIT);
            }
            0
        }
        Err(CompileError::Internal(violation)) => panic!("{violation}\n{text}"),
        Err(CompileError::Refused(diagnostics)) => {
            assert!(!diagnostics.is_empty(), "refused without a reason\n{text}");
            for diagnostic in &diagnostics {
                let related = diagnostic.related.iter().map(|related| related.range);
                let edited = diagnostic.edits.iter().map(|edit| edit.range);
                for range in std::iter::once(diagnostic.range)
                    .chain(related)
                    .chain(edited)
                {
                    assert!(
                        text.get(range.start..range.end).is_some(),
                        "{diagnostic:?}\n{text}"
                    );
                }
            }
            diagnostics
                .iter()
                .filter(|diagnostic| diagnostic.code < DiagnosticCode::TypeMismatch)
                .count()
        }
    }
}

/// Runs the check for every text of the programs, each on its own thread.
fn for_every_text(groups: &[&str], check: fn(&str)) {
    std::thread::scope(|scope| {
        for case in groups.iter().flat_map(|group| programs(group)) {
            for file in case.sources.files() {
                let text = file.text().to_string();
                scope.spawn(move || on_compiler_stack(|| check(&text)).unwrap());
            }
        }
    });
}

#[test]
fn a_program_can_end_at_every_byte() {
    for_every_text(&["accepted"], |text| {
        for end in 0..text.len() {
            if let Some(beginning) = text.get(..end) {
                let count = answer(beginning);
                assert!(count <= 2, "{count} diagnostics\n{beginning}");
            }
        }
    });
}

#[test]
fn a_program_can_lack_or_repeat_every_token() {
    for_every_text(&["accepted", "refused", "stops"], |text| {
        let tokens = lex(FileIndex(0), text).tokens;
        for pair in tokens.windows(2) {
            let (token, next) = (pair[0].range, pair[1].range);
            let word = &text[token.start..token.end];
            answer(&format!("{}{}", &text[..token.start], &text[token.end..]));
            answer(&format!(
                "{} {word}{}",
                &text[..token.end],
                &text[token.end..]
            ));
            let following = &text[next.start..next.end];
            answer(&format!(
                "{}{following} {word}{}",
                &text[..token.start],
                &text[next.end..]
            ));
        }
    });
}

#[test]
fn unusual_texts_get_an_answer() {
    let deep = 10_000;
    let texts = [
        String::new(),
        " \r\n\t".to_string(),
        "\u{feff}".to_string(),
        "\0".to_string(),
        "/*".to_string(),
        "\"".to_string(),
        "'".to_string(),
        "\\".to_string(),
        "test \"".to_string(),
        "test \"\\".to_string(),
        "0x".to_string(),
        "(".repeat(deep),
        ")".repeat(deep),
        "{".repeat(deep),
        "}".repeat(deep),
        "\u{1F600}".repeat(deep),
        format!(
            "int f() {{ return {}1{}; }}",
            "(".repeat(deep),
            ")".repeat(deep)
        ),
        format!("int f() {{ return {}", "(".repeat(deep)),
        format!("void f() {{ {}", "{ ".repeat(deep)),
        format!("void f() {{ {}", "if (true) ".repeat(deep)),
        format!("void f() {{ {}", "while (true) { ".repeat(deep)),
        format!("bool f() {{ return {}true; }}", "!".repeat(deep)),
        format!("int f() {{ return {}1; }}", "(int)".repeat(deep)),
        format!("int f() {{ return {}", "int(".repeat(deep)),
        format!("{}> f() {{ }}", "vector<".repeat(deep)),
        "int x = 1; ".repeat(deep),
        "int f( ".repeat(deep),
        "; ".repeat(deep),
    ];
    for text in &texts {
        on_compiler_stack(|| answer(text)).unwrap();
    }
}
