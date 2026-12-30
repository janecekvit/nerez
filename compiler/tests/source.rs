use nerez::source::{LoadError, Position, SourceFile, SourceSet};
use std::fs;
use std::path::{Path, PathBuf};

struct TemporaryDirectory {
    path: PathBuf,
}

impl TemporaryDirectory {
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("source-{name}"));
        if path.exists() {
            fs::remove_dir_all(&path).unwrap();
        }
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn write(&self, relative_path: &str, content: impl AsRef<[u8]>) {
        let path = self.path.join(relative_path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

fn paths(sources: &SourceSet) -> Vec<&str> {
    sources.files().iter().map(SourceFile::path).collect()
}

#[test]
fn columns_count_code_points_and_offsets_count_bytes() {
    let file = SourceFile::new("a.nz", "// žluť\nx");

    assert_eq!(
        file.position("// žl".len()),
        Position {
            line: 1,
            column: 6,
            offset: 6
        }
    );
    assert_eq!(
        file.position(file.text().len()),
        Position {
            line: 2,
            column: 2,
            offset: 11
        }
    );
}

#[test]
fn a_carriage_return_belongs_to_the_end_of_its_line() {
    let file = SourceFile::new("a.nz", "one\r\ntwo\r\n");

    assert_eq!(file.line_text(1), "one");
    assert_eq!(file.line_text(2), "two");
    assert_eq!(file.line_text(3), "");
    assert_eq!(file.position(5).line, 2);
}

#[test]
fn a_byte_order_mark_takes_no_column() {
    let file = SourceFile::new("a.nz", "\u{feff}int");

    assert_eq!(file.position(3).column, 1);
    assert_eq!(file.position(3).offset, 3);
    assert_eq!(file.position(0).column, 1);
    assert_eq!(file.line_text(1), "int");
}

#[test]
fn a_directory_gives_all_its_source_files_in_the_order_of_their_paths() {
    let directory = TemporaryDirectory::new("order");
    directory.write("zebra.nz", "");
    directory.write("inner/deep/one.nz", "");
    directory.write("inner/a.nz", "");
    directory.write("inner.nz", "");
    directory.write("notes.txt", "");
    directory.write(".hidden/skipped.nz", "");
    directory.write("inner/.git/skipped.nz", "");

    let sources = SourceSet::load(&directory.path).unwrap();

    assert_eq!(
        paths(&sources),
        ["inner.nz", "inner/a.nz", "inner/deep/one.nz", "zebra.nz"]
    );
}

#[test]
fn a_file_is_reported_by_its_name() {
    let directory = TemporaryDirectory::new("single");
    directory.write("inner/příklad jedna.nz", "text");

    let sources = SourceSet::load(&directory.path.join("inner/příklad jedna.nz")).unwrap();

    assert_eq!(paths(&sources), ["příklad jedna.nz"]);
    assert_eq!(sources.files()[0].text(), "text");
}

#[test]
fn a_link_to_a_directory_is_not_followed() {
    let directory = TemporaryDirectory::new("link");
    directory.write("program/a.nz", "");
    directory.write("elsewhere/b.nz", "");
    let link = directory.path.join("program").join("link");
    let target = directory.path.join("elsewhere");
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    {
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .unwrap()
            .status;
        assert!(status.success());
    }

    let sources = SourceSet::load(&directory.path.join("program")).unwrap();

    assert_eq!(paths(&sources), ["a.nz"]);
}

#[test]
fn what_cannot_be_loaded_says_why() {
    let directory = TemporaryDirectory::new("errors");
    directory.write("empty/readme.txt", "");
    directory.write("binary/a.nz", b"int \xff");

    assert!(matches!(
        SourceSet::load(&directory.path.join("missing")),
        Err(LoadError::NotFound { .. })
    ));
    assert!(matches!(
        SourceSet::load(&directory.path.join("empty")),
        Err(LoadError::NoSourceFile { .. })
    ));
    assert!(matches!(
        SourceSet::load(&directory.path.join("empty/readme.txt")),
        Err(LoadError::NotASourceFile { .. })
    ));
    assert!(matches!(
        SourceSet::load(&directory.path.join("binary")),
        Err(LoadError::NotUtf8 { offset: 4, .. })
    ));
}
