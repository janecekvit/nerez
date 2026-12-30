//! Helpers of the tests that work with the programs in `tests/programs`.

use nerez::diagnostics::Diagnostic;
use nerez::source::{SourceFile, SourceSet};
use std::path::{Path, PathBuf};

pub struct ProgramCase {
    pub path: PathBuf,
    pub sources: SourceSet,
}

/// Every file and every directory with `.nz` files directly under the group is one program.
pub fn programs(group: &str) -> Vec<ProgramCase> {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/programs")
        .join(group);
    let mut cases: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let sources = SourceSet::load(&path).unwrap();
            ProgramCase { path, sources }
        })
        .collect();
    assert!(!cases.is_empty());
    cases.sort_by(|left, right| left.path.cmp(&right.path));
    cases
}

/// The rests of the lines that start with `// <directive> `, each with the path of its file.
pub fn directives<'source>(
    sources: &'source SourceSet,
    directive: &str,
) -> Vec<(&'source str, &'source str)> {
    let start = format!("// {directive} ");
    sources
        .files()
        .iter()
        .flat_map(|file| file.text().lines().map(move |line| (file.path(), line)))
        .filter_map(|(path, line)| Some((path, line.strip_prefix(&start)?)))
        .collect()
}

/// The program after all edits of the diagnostics.
pub fn apply_edits<'edits>(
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
