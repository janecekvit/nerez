//! Source files, positions and ranges.

use std::fmt;
use std::fs;
use std::io;
use std::ops::Index;
use std::path::{Path, PathBuf};

const BYTE_ORDER_MARK: &str = "\u{feff}";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FileIndex(pub usize);

/// A half-open range of bytes in one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceRange {
    pub file: FileIndex,
    pub start: usize,
    pub end: usize,
}

impl SourceRange {
    pub fn to(self, last: SourceRange) -> SourceRange {
        SourceRange {
            end: last.end,
            ..self
        }
    }

    pub fn end_point(self) -> SourceRange {
        SourceRange {
            start: self.end,
            ..self
        }
    }
}

/// Lines and columns start at 1 and columns count code points; the offset counts bytes from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: usize,
    pub column: usize,
    pub offset: usize,
}

#[derive(Debug)]
pub struct SourceFile {
    path: String,
    text: String,
    line_starts: Vec<usize>,
}

impl SourceFile {
    pub fn new(path: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into();
        let first_line = if text.starts_with(BYTE_ORDER_MARK) {
            BYTE_ORDER_MARK.len()
        } else {
            0
        };
        let line_starts = std::iter::once(first_line)
            .chain(text.match_indices('\n').map(|(offset, _)| offset + 1))
            .collect();
        Self {
            path: path.into(),
            text,
            line_starts,
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn position(&self, offset: usize) -> Position {
        let line = self
            .line_starts
            .partition_point(|start| *start <= offset)
            .max(1);
        let line_start = self.line_starts[line - 1].min(offset);
        Position {
            line,
            column: self.text[line_start..offset].chars().count() + 1,
            offset,
        }
    }

    /// The text of a line without its end.
    pub fn line_text(&self, line: usize) -> &str {
        let start = self.line_starts[line - 1];
        let rest = &self.text[start..];
        let text = rest.split_once('\n').map_or(rest, |(text, _)| text);
        text.strip_suffix('\r').unwrap_or(text)
    }
}

/// All files of one program.
#[derive(Debug)]
pub struct SourceSet {
    files: Vec<SourceFile>,
}

impl SourceSet {
    pub fn from_files(files: Vec<SourceFile>) -> Self {
        Self { files }
    }

    /// Loads one file, or every source file under a directory.
    pub fn load(argument: &Path) -> Result<Self, LoadError> {
        let metadata = fs::metadata(argument).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => LoadError::NotFound {
                path: argument.to_owned(),
            },
            _ => unreadable(argument, error),
        })?;
        if metadata.is_dir() {
            return Self::load_directory(argument);
        }
        let name = argument.file_name().unwrap_or_default();
        if !metadata.is_file() || !is_source_name(Path::new(name)) {
            return Err(LoadError::NotASourceFile {
                path: argument.to_owned(),
            });
        }
        let file = load_file(argument, Path::new(name))?;
        Ok(Self::from_files(vec![file]))
    }

    fn load_directory(root: &Path) -> Result<Self, LoadError> {
        let mut files = Vec::new();
        let mut pending_directories = vec![PathBuf::new()];
        while let Some(relative_directory) = pending_directories.pop() {
            let directory = root.join(&relative_directory);
            let entries =
                fs::read_dir(&directory).map_err(|error| unreadable(&directory, error))?;
            for entry in entries {
                let entry = entry.map_err(|error| unreadable(&directory, error))?;
                let path = entry.path();
                let relative_path = relative_directory.join(entry.file_name());
                let entry_type = entry
                    .file_type()
                    .map_err(|error| unreadable(&path, error))?;
                if entry_type.is_dir() {
                    if !entry.file_name().as_encoded_bytes().starts_with(b".") {
                        pending_directories.push(relative_path);
                    }
                } else if is_source_name(&relative_path) {
                    let metadata = fs::metadata(&path).map_err(|error| unreadable(&path, error))?;
                    if metadata.is_file() {
                        files.push(load_file(&path, &relative_path)?);
                    }
                }
            }
        }
        if files.is_empty() {
            return Err(LoadError::NoSourceFile {
                path: root.to_owned(),
            });
        }
        files.sort_by(|left, right| left.path.cmp(&right.path));
        Ok(Self::from_files(files))
    }

    pub fn files(&self) -> &[SourceFile] {
        &self.files
    }

    pub fn text(&self, range: SourceRange) -> &str {
        &self[range.file].text[range.start..range.end]
    }
}

impl Index<FileIndex> for SourceSet {
    type Output = SourceFile;

    fn index(&self, index: FileIndex) -> &SourceFile {
        &self.files[index.0]
    }
}

fn is_source_name(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "nz")
}

fn load_file(path: &Path, relative_path: &Path) -> Result<SourceFile, LoadError> {
    let components: Option<Vec<&str>> = relative_path
        .components()
        .map(|component| component.as_os_str().to_str())
        .collect();
    let Some(components) = components else {
        return Err(LoadError::NameNotUtf8 {
            path: path.to_owned(),
        });
    };
    let content = fs::read(path).map_err(|error| unreadable(path, error))?;
    let text = String::from_utf8(content).map_err(|error| LoadError::NotUtf8 {
        path: path.to_owned(),
        offset: error.utf8_error().valid_up_to(),
    })?;
    Ok(SourceFile::new(components.join("/"), text))
}

fn unreadable(path: &Path, error: io::Error) -> LoadError {
    LoadError::Unreadable {
        path: path.to_owned(),
        error,
    }
}

/// Why a command has no program to work on.
#[derive(Debug)]
pub enum LoadError {
    NotFound { path: PathBuf },
    NotASourceFile { path: PathBuf },
    NoSourceFile { path: PathBuf },
    Unreadable { path: PathBuf, error: io::Error },
    NotUtf8 { path: PathBuf, offset: usize },
    NameNotUtf8 { path: PathBuf },
}

impl fmt::Display for LoadError {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::NotFound { path } => write!(formatter, "`{}` does not exist", path.display()),
            Self::NotASourceFile { path } => {
                write!(formatter, "`{}` is not a `.nz` file", path.display())
            }
            Self::NoSourceFile { path } => {
                write!(
                    formatter,
                    "there is no `.nz` file under `{}`",
                    path.display()
                )
            }
            Self::Unreadable { path, error } => {
                write!(formatter, "`{}` cannot be read: {error}", path.display())
            }
            Self::NotUtf8 { path, offset } => write!(
                formatter,
                "`{}` is not valid UTF-8 at byte {offset}",
                path.display()
            ),
            Self::NameNotUtf8 { path } => {
                write!(
                    formatter,
                    "the name of `{}` is not valid UTF-8",
                    path.display()
                )
            }
        }
    }
}
