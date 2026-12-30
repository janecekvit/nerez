use crate::common::{directives, programs};
use nerez::diagnostics::render_place;
use nerez::intermediate::Program;
use nerez::interpreter::{DEFAULT_STEP_LIMIT, Stop, run};
use nerez::lexer::{TokenKind, lex};
use nerez::source::{FileIndex, SourceSet};
use nerez::{compile, on_compiler_stack};
use std::collections::BTreeSet;

fn compiled(sources: &SourceSet) -> Program {
    on_compiler_stack(|| compile(sources)).unwrap().unwrap()
}

fn run_tests(program: &Program, step_limit: u64) -> Vec<Result<(), Stop>> {
    program
        .tests
        .iter()
        .map(|test| run(program, test.function, &[], step_limit).map(|_| ()))
        .collect()
}

#[test]
fn accepted_programs_pass_their_tests() {
    for case in programs("accepted") {
        let program = compiled(&case.sources);
        assert!(!program.tests.is_empty());
        let outcomes = run_tests(&program, DEFAULT_STEP_LIMIT);
        for (test, outcome) in program.tests.iter().zip(outcomes) {
            if let Err(stop) = outcome {
                let place = render_place(&case.sources, stop.range);
                panic!("\"{}\" at {place}: {}", test.name, stop.reason);
            }
        }
    }
}

#[test]
fn accepted_programs_use_the_whole_language() {
    let mut used = BTreeSet::new();
    for case in programs("accepted") {
        for file in case.sources.files() {
            for token in lex(FileIndex(0), file.text()).tokens {
                if !matches!(token.kind, TokenKind::StringLiteral) {
                    used.insert(file.text()[token.range.start..token.range.end].to_string());
                }
            }
        }
    }
    let language = "assert auto bool break byte continue else false float for if int mut return test \
        true void while ( ) { } ; , = += -= *= /= %= ++ -- + - * / % == != < <= > >= && || !";
    let unused: Vec<_> = language
        .split_whitespace()
        .filter(|word| !used.contains(*word))
        .collect();

    assert_eq!(unused, [""; 0]);
}

#[test]
fn programs_stop_with_their_reason_at_their_place() {
    for case in programs("stops") {
        let expected: Vec<&str> = directives(&case.sources, "expect-stop")
            .iter()
            .map(|(_, expectation)| *expectation)
            .collect();
        let step_limit = directives(&case.sources, "step-limit")
            .first()
            .map_or(DEFAULT_STEP_LIMIT, |(_, limit)| limit.parse().unwrap());
        let found: Vec<String> = run_tests(&compiled(&case.sources), step_limit)
            .into_iter()
            .map(|outcome| match outcome {
                Ok(()) => "passed".to_string(),
                Err(stop) => {
                    let position = case.sources[stop.range.file].position(stop.range.start);
                    format!("{}:{} {}", position.line, position.column, stop.reason)
                }
            })
            .collect();

        assert_eq!(found, expected, "{}", case.path.display());
    }
}
