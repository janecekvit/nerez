//! The code blocks of the language guide do what the guide says.

use nerez::diagnostics::render_text;
use nerez::interpreter::{DEFAULT_STEP_LIMIT, run};
use nerez::report::{TestReport, tests_as_text};
use nerez::source::{SourceFile, SourceSet};
use nerez::{CompileError, compile, on_compiler_stack};

struct CodeBlock {
    line: usize,
    information: String,
    text: String,
}

fn code_blocks(guide: &str) -> Vec<CodeBlock> {
    let mut blocks: Vec<CodeBlock> = Vec::new();
    let mut is_inside = false;
    for (index, line) in guide.lines().enumerate() {
        if let Some(information) = line.strip_prefix("```") {
            is_inside = !is_inside;
            if is_inside {
                blocks.push(CodeBlock {
                    line: index + 1,
                    information: information.to_string(),
                    text: String::new(),
                });
            }
        } else if is_inside {
            let block = blocks.last_mut().unwrap();
            block.text.push_str(line);
            block.text.push('\n');
        }
    }
    assert!(!is_inside, "the last code block has no end");
    blocks
}

struct Outcome {
    codes: Vec<&'static str>,
    /// Whether the program is right and all its tests pass.
    has_passed: bool,
    text: String,
}

fn outcome(program: &str) -> Outcome {
    let sources = SourceSet::from_files(vec![SourceFile::new("example.nz", program)]);
    match on_compiler_stack(|| compile(&sources)).unwrap() {
        Ok(program) => {
            let reports: Vec<_> = program
                .tests
                .iter()
                .map(|test| TestReport {
                    name: &test.name,
                    name_range: test.name_range,
                    stop: run(&program, test.function, &[], DEFAULT_STEP_LIMIT).err(),
                })
                .collect();
            Outcome {
                codes: Vec::new(),
                has_passed: reports.iter().all(|report| report.stop.is_none()),
                text: tests_as_text(&program, &sources, &reports),
            }
        }
        Err(CompileError::Refused(diagnostics)) => Outcome {
            codes: diagnostics
                .iter()
                .map(|diagnostic| diagnostic.code.text())
                .collect(),
            has_passed: false,
            text: diagnostics
                .iter()
                .map(|diagnostic| render_text(&sources, diagnostic))
                .collect(),
        },
        Err(CompileError::Internal(violation)) => panic!("{violation}"),
    }
}

#[test]
fn every_code_block_of_the_guide_is_true() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/language.md");
    let blocks = code_blocks(&std::fs::read_to_string(path).unwrap());
    let mut last_output = None;
    for block in &blocks {
        let place = format!("docs/language.md:{}", block.line);
        if block.information == "text" {
            assert_eq!(last_output.as_ref(), Some(&block.text), "{place}");
            continue;
        }
        let outcome = outcome(&block.text);
        match block.information.split(' ').collect::<Vec<_>>().as_slice() {
            ["cpp"] => assert!(outcome.has_passed, "{place}\n{}", outcome.text),
            ["cpp", "stops"] => {
                assert!(!outcome.has_passed, "{place}");
                assert!(outcome.codes.is_empty(), "{place}\n{}", outcome.text);
            }
            ["cpp", "refused", codes @ ..] => assert_eq!(outcome.codes, codes, "{place}"),
            _ => panic!("{place}: nothing checks a block `{}`", block.information),
        }
        last_output = Some(outcome.text);
    }
    assert!(blocks.len() > 8);
}

#[test]
fn the_example_passes() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/numbers.nz");
    let outcome = outcome(&std::fs::read_to_string(path).unwrap());

    assert!(outcome.has_passed, "{}", outcome.text);
}
