use nerez::diagnostics::{Diagnostic, DiagnosticCode, Edit, Related, render_text, sort};
use nerez::source::{FileIndex, SourceFile, SourceRange, SourceSet};

fn range(start: usize, end: usize) -> SourceRange {
    SourceRange {
        file: FileIndex(0),
        start,
        end,
    }
}

#[test]
fn text_shows_the_place_the_source_the_reason_and_the_edit() {
    let sources = SourceSet::from_files(vec![SourceFile::new(
        "source/total.nz",
        "void run()\n{\n\tfloat ratio = 1;\n}\n",
    )]);
    let diagnostic = Diagnostic {
        code: DiagnosticCode::TypeMismatch,
        message: "expected `float`, found `int`".to_string(),
        reason: "a number changes its type only when the program says so".to_string(),
        range: range(28, 29),
        related: vec![Related {
            message: "declared here".to_string(),
            range: range(20, 25),
        }],
        edits: vec![Edit {
            range: range(28, 29),
            replacement: "1.0".to_string(),
        }],
    };

    assert_eq!(
        render_text(&sources, &diagnostic),
        "source/total.nz:3:16: error N0301: expected `float`, found `int`\n\
         \x20   \tfloat ratio = 1;\n\
         \x20   \t              ^\n\
         \x20 reason: a number changes its type only when the program says so\n\
         \x20 related: source/total.nz:3:8: declared here\n\
         \x20 edit: at 3:16 replace `1` with `1.0`\n"
    );
}

#[test]
fn an_empty_range_is_shown_and_its_edit_inserts() {
    let sources = SourceSet::from_files(vec![SourceFile::new("a.nz", "return 1")]);
    let mut diagnostic = Diagnostic::new(
        DiagnosticCode::UnexpectedToken,
        range(8, 8),
        "expected `;`",
        "why",
    );
    diagnostic.edits.push(Edit {
        range: range(8, 8),
        replacement: ";".to_string(),
    });

    let text = render_text(&sources, &diagnostic);

    assert!(text.contains("    return 1\n            ^\n"), "{text}");
    assert!(text.contains("  edit: at 1:9 insert `;`\n"), "{text}");
}

#[test]
fn a_deletion_is_named_so() {
    let sources = SourceSet::from_files(vec![SourceFile::new("a.nz", "const int one = 1;")]);
    let mut diagnostic =
        Diagnostic::new(DiagnosticCode::NotInNerez, range(0, 5), "no `const`", "why");
    diagnostic.edits.push(Edit {
        range: range(0, 6),
        replacement: String::new(),
    });

    assert!(render_text(&sources, &diagnostic).contains("  edit: at 1:1 delete `const `\n"));
}

#[test]
fn diagnostics_are_sorted_by_file_and_place() {
    let at = |file: usize, start: usize| {
        let range = SourceRange {
            file: FileIndex(file),
            start,
            end: start + 1,
        };
        Diagnostic::new(DiagnosticCode::UnknownName, range, "", "")
    };
    let mut diagnostics = vec![at(1, 0), at(0, 9), at(0, 2)];

    sort(&mut diagnostics);

    let places: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| (diagnostic.range.file.0, diagnostic.range.start))
        .collect();
    assert_eq!(places, [(0, 2), (0, 9), (1, 0)]);
}

#[test]
fn codes_are_unique_and_sorted() {
    let codes: Vec<_> = DiagnosticCode::ALL.iter().map(|code| code.text()).collect();

    assert!(codes.is_sorted());
    assert!(codes.windows(2).all(|pair| pair[0] != pair[1]));
}
