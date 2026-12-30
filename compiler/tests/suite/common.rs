use nerez::source::SourceSet;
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
