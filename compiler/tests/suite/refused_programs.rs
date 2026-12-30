use crate::common::{directives, programs};
use nerez::diagnostics::{Diagnostic, DiagnosticCode, render_text};
use nerez::source::{SourceFile, SourceSet};
use nerez::{analyze, on_compiler_stack};
use std::collections::{BTreeMap, BTreeSet};

fn diagnostics_of(sources: &SourceSet) -> Vec<Diagnostic> {
    on_compiler_stack(|| analyze(sources).err().unwrap_or_default()).unwrap()
}

fn count_by_code(diagnostics: &[Diagnostic]) -> BTreeMap<DiagnosticCode, usize> {
    let mut counts = BTreeMap::new();
    for diagnostic in diagnostics {
        *counts.entry(diagnostic.code).or_default() += 1;
    }
    counts
}

/// The program after all edits of the diagnostics.
fn apply_edits<'edits>(
    sources: &SourceSet,
    diagnostics: impl Iterator<Item = &'edits Diagnostic>,
) -> SourceSet {
    let mut texts: Vec<String> = sources
        .files()
        .iter()
        .map(|file| file.text().to_string())
        .collect();
    let mut edits: Vec<_> = diagnostics
        .flat_map(|diagnostic| &diagnostic.edits)
        .collect();
    edits.sort_by_key(|edit| edit.range);
    for pair in edits.windows(2) {
        let is_apart =
            pair[0].range.file != pair[1].range.file || pair[0].range.end <= pair[1].range.start;
        assert!(is_apart, "{pair:?} overlap");
    }
    for edit in edits.iter().rev() {
        texts[edit.range.file.0].replace_range(edit.range.start..edit.range.end, &edit.replacement);
    }
    let files = sources.files().iter().zip(texts);
    SourceSet::from_files(
        files
            .map(|(file, text)| SourceFile::new(file.path(), text))
            .collect(),
    )
}

#[test]
fn every_refused_program_gives_exactly_its_diagnostics() {
    let mut failures = Vec::new();
    for case in programs("refused") {
        let expected: Vec<String> = directives(&case.sources, "expect-error")
            .iter()
            .map(|(path, expectation)| format!("{path} {expectation}"))
            .collect();
        assert!(!expected.is_empty(), "{}", case.path.display());
        let diagnostics = diagnostics_of(&case.sources);
        let found: Vec<String> = diagnostics
            .iter()
            .map(|diagnostic| {
                let file = &case.sources[diagnostic.range.file];
                let position = file.position(diagnostic.range.start);
                format!(
                    "{} {} {}:{}",
                    file.path(),
                    diagnostic.code.text(),
                    position.line,
                    position.column
                )
            })
            .collect();
        if found != expected {
            let texts: String = diagnostics
                .iter()
                .map(|diagnostic| render_text(&case.sources, diagnostic))
                .collect();
            failures.push(format!(
                "{}\nexpected {expected:#?}\nfound {found:#?}\n{texts}",
                case.path.display()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn every_code_has_a_refused_program() {
    let covered: BTreeSet<String> = programs("refused")
        .iter()
        .flat_map(|case| {
            directives(&case.sources, "expect-error")
                .iter()
                .map(|(_, expectation)| expectation[..5].to_string())
                .collect::<Vec<_>>()
        })
        .collect();
    let known: BTreeSet<String> = DiagnosticCode::ALL
        .iter()
        .map(|code| code.text().to_string())
        .collect();

    assert_eq!(covered, known);
}

#[test]
fn every_diagnostic_has_a_message_and_a_reason() {
    for case in programs("refused") {
        for diagnostic in diagnostics_of(&case.sources) {
            assert!(!diagnostic.message.is_empty(), "{diagnostic:?}");
            assert!(!diagnostic.reason.is_empty(), "{diagnostic:?}");
        }
    }
}

#[test]
fn the_edits_of_a_diagnostic_remove_it_and_add_no_other() {
    let mut edited_codes = BTreeSet::new();
    for case in programs("refused") {
        let before = diagnostics_of(&case.sources);
        for diagnostic in before
            .iter()
            .filter(|diagnostic| !diagnostic.edits.is_empty())
        {
            edited_codes.insert(diagnostic.code);
            let edited = apply_edits(&case.sources, std::iter::once(diagnostic));
            let mut expected = count_by_code(&before);
            let count = expected.get_mut(&diagnostic.code).unwrap();
            *count -= 1;
            expected.retain(|_, count| *count > 0);
            assert_eq!(
                count_by_code(&diagnostics_of(&edited)),
                expected,
                "{} {diagnostic:?}",
                case.path.display()
            );
        }
        let edited = apply_edits(&case.sources, before.iter());
        let after = diagnostics_of(&edited);
        assert!(
            after.iter().all(|diagnostic| diagnostic.edits.is_empty()),
            "{} {after:?}",
            case.path.display()
        );
    }
    for code in [
        DiagnosticCode::MalformedNumber,
        DiagnosticCode::UnexpectedToken,
        DiagnosticCode::NotInNerez,
        DiagnosticCode::UnknownType,
        DiagnosticCode::TypeMismatch,
        DiagnosticCode::WrongOperandType,
        DiagnosticCode::ImmutableVariable,
    ] {
        assert!(edited_codes.contains(&code), "no edit for {code:?}");
    }
}
