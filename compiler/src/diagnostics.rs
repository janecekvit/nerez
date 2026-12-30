//! Diagnostics: their codes, their data and their text form.

use crate::source::{SourceRange, SourceSet};
use std::fmt::Write;

const LONGEST_SHOWN_LINE: usize = 200;

macro_rules! diagnostic_codes {
    ($($name:ident = $text:literal,)+) => {
        /// The codes are stable: a number is never used again for something else.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum DiagnosticCode {
            $($name,)+
        }

        impl DiagnosticCode {
            pub const ALL: &[DiagnosticCode] = &[$(DiagnosticCode::$name,)+];

            pub fn text(self) -> &'static str {
                match self {
                    $(DiagnosticCode::$name => $text,)+
                }
            }
        }
    };
}

diagnostic_codes! {
    UnexpectedCharacter = "N0101",
    UnfinishedComment = "N0102",
    UnfinishedString = "N0103",
    MalformedNumber = "N0104",
    NumberTooLarge = "N0105",
    UnknownEscape = "N0106",
    UnexpectedToken = "N0201",
    NestingTooDeep = "N0202",
    NotSupportedYet = "N0203",
    NotInNerez = "N0204",
    ChainedComparison = "N0205",
    AssignmentAsExpression = "N0206",
    MissingInitializer = "N0207",
    NotAssignable = "N0208",
    TypeMismatch = "N0301",
    UnknownName = "N0302",
    UnknownFunction = "N0303",
    UnknownType = "N0304",
    NameAlreadyUsed = "N0305",
    TestNameAlreadyUsed = "N0306",
    ImmutableVariable = "N0307",
    WrongArgumentCount = "N0308",
    WrongOperandType = "N0309",
    ImpossibleConversion = "N0310",
    LiteralDoesNotFit = "N0311",
    UnusedResult = "N0312",
    NoValue = "N0313",
    AutoOutsideLocal = "N0314",
    MissingReturn = "N0401",
    WrongReturn = "N0402",
    OutsideLoop = "N0403",
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Related {
    pub message: String,
    pub range: SourceRange,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: SourceRange,
    pub replacement: String,
}

/// One mistake in the program. The edits are there only when applying all of them fixes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub message: String,
    pub reason: String,
    pub range: SourceRange,
    pub related: Vec<Related>,
    pub edits: Vec<Edit>,
}

impl Diagnostic {
    pub fn new(
        code: DiagnosticCode,
        range: SourceRange,
        message: impl Into<String>,
        reason: impl Into<String>,
    ) -> Self {
        Self {
            code,
            message: message.into(),
            reason: reason.into(),
            range,
            related: Vec::new(),
            edits: Vec::new(),
        }
    }

    pub fn with_related(mut self, range: SourceRange, message: impl Into<String>) -> Self {
        self.related.push(Related {
            message: message.into(),
            range,
        });
        self
    }

    pub fn with_edit(mut self, range: SourceRange, replacement: impl Into<String>) -> Self {
        self.edits.push(Edit {
            range,
            replacement: replacement.into(),
        });
        self
    }
}

/// Orders diagnostics by file and place.
pub fn sort(diagnostics: &mut [Diagnostic]) {
    diagnostics.sort_by_key(|diagnostic| (diagnostic.range, diagnostic.code));
}

pub fn render_text(sources: &SourceSet, diagnostic: &Diagnostic) -> String {
    let mut text = format!(
        "{}: error {}: {}\n",
        render_place(sources, diagnostic.range),
        diagnostic.code.text(),
        diagnostic.message
    );
    text.push_str(&render_excerpt(sources, diagnostic.range));
    writeln!(text, "  reason: {}", diagnostic.reason).unwrap();
    for related in &diagnostic.related {
        let place = render_place(sources, related.range);
        writeln!(text, "  related: {place}: {}", related.message).unwrap();
    }
    for edit in &diagnostic.edits {
        let position = sources[edit.range.file].position(edit.range.start);
        let place = format!("{}:{}", position.line, position.column);
        let old_text = sources.text(edit.range);
        let new_text = &edit.replacement;
        if old_text.is_empty() {
            writeln!(text, "  edit: at {place} insert `{new_text}`").unwrap();
        } else if new_text.is_empty() {
            writeln!(text, "  edit: at {place} delete `{old_text}`").unwrap();
        } else {
            writeln!(
                text,
                "  edit: at {place} replace `{old_text}` with `{new_text}`"
            )
            .unwrap();
        }
    }
    text
}

/// The place as `file:line:column`.
pub fn render_place(sources: &SourceSet, range: SourceRange) -> String {
    let file = &sources[range.file];
    let position = file.position(range.start);
    format!("{}:{}:{}", file.path(), position.line, position.column)
}

/// The first line of the range with the range underlined.
pub fn render_excerpt(sources: &SourceSet, range: SourceRange) -> String {
    let file = &sources[range.file];
    let start = file.position(range.start);
    let line = file.line_text(start.line);
    if line.len() > LONGEST_SHOWN_LINE {
        return String::new();
    }
    let indentation: String = line
        .chars()
        .take(start.column - 1)
        .map(|character| if character == '\t' { '\t' } else { ' ' })
        .collect();
    let end = file.position(range.end);
    let last_column = if end.line == start.line {
        end.column
    } else {
        line.chars().count() + 1
    };
    let underline = "^".repeat(last_column.saturating_sub(start.column).max(1));
    format!("    {line}\n    {indentation}{underline}\n")
}
