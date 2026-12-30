//! The commands: what they are asked for and what they answer.

use crate::interpreter::{DEFAULT_STEP_LIMIT, run};
use crate::json::Json;
use crate::report::{TestReport, diagnostics_as_json, tests_as_json, tests_as_text};
use crate::source::SourceSet;
use crate::{CompileError, compile, diagnostics};
use std::ffi::OsString;
use std::path::PathBuf;

/// The program is wrong or a test did not pass.
const NOT_SUCCEEDED: u8 = 1;
/// The command has nothing to answer about.
pub const CANNOT_RUN: u8 = 2;

const JSON_VERSION: usize = 1;

const USAGE: &str = "\
usage:
  nerez check [path] [--json]
  nerez test [path] [--json] [--step-limit <count>]

The path is a `.nz` file or a directory, the current directory by default.
";

pub struct Answer {
    pub standard_output: String,
    pub standard_error: String,
    pub exit_code: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    Check,
    Test,
}

impl Command {
    fn name(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Test => "test",
        }
    }
}

struct Request {
    command: Command,
    path: PathBuf,
    as_json: bool,
    step_limit: u64,
}

/// Runs a command.
pub fn answer(arguments: &[OsString]) -> Answer {
    let as_json = arguments.iter().any(|argument| argument == "--json");
    let request = match parse(arguments) {
        Ok(request) => request,
        Err(message) if as_json => return failure_as_json(None, &message),
        Err(message) => return failure_as_text(&format!("{message}\n\n{USAGE}")),
    };
    let result = SourceSet::load(&request.path)
        .map_err(|error| error.to_string())
        .and_then(|sources| execute(&request, &sources));
    match result {
        Ok(answer) => answer,
        Err(message) if as_json => failure_as_json(Some(request.command), &message),
        Err(message) => failure_as_text(&format!("{message}\n")),
    }
}

fn parse(arguments: &[OsString]) -> Result<Request, String> {
    let mut command = None;
    let mut path = None;
    let mut as_json = false;
    let mut step_limit = None;
    let mut remaining = arguments.iter();
    while let Some(argument) = remaining.next() {
        let text = argument.to_string_lossy();
        if text == "--json" {
            as_json = true;
        } else if text == "--step-limit" {
            let count = remaining.next().and_then(|count| count.to_str());
            let count = count.and_then(|count| count.parse().ok());
            let limit = count.filter(|count: &u64| *count > 0);
            step_limit = Some(limit.ok_or("`--step-limit` needs a number from 1")?);
        } else if text.starts_with('-') {
            return Err(format!("unknown option `{text}`"));
        } else if command.is_none() {
            command = Some(match text.as_ref() {
                "check" => Command::Check,
                "test" => Command::Test,
                _ => return Err(format!("unknown command `{text}`")),
            });
        } else if path.is_none() {
            path = Some(PathBuf::from(argument));
        } else {
            return Err("more than one path".to_string());
        }
    }
    let command = command.ok_or("no command")?;
    if command == Command::Check && step_limit.is_some() {
        return Err("`--step-limit` belongs to `nerez test`".to_string());
    }
    Ok(Request {
        command,
        path: path.unwrap_or_else(|| PathBuf::from(".")),
        as_json,
        step_limit: step_limit.unwrap_or(DEFAULT_STEP_LIMIT),
    })
}

/// The error is a defect of the compiler.
fn execute(request: &Request, sources: &SourceSet) -> Result<Answer, String> {
    let program = match compile(sources) {
        Ok(program) => program,
        Err(CompileError::Refused(diagnostics)) => {
            return Ok(refused(request, sources, &diagnostics));
        }
        Err(CompileError::Internal(violation)) => {
            return Err(format!(
                "internal error, a defect of the compiler: {violation}"
            ));
        }
    };
    if request.command == Command::Check {
        let standard_output = if request.as_json {
            as_json_line(request.command, true, Vec::new(), None)
        } else {
            format!("no errors in {}\n", counted(sources.files().len(), "file"))
        };
        return Ok(succeeded_when(true, standard_output));
    }
    let reports: Vec<TestReport> = program
        .tests
        .iter()
        .map(|test| TestReport {
            name: &test.name,
            name_range: test.name_range,
            stop: run(&program, test.function, &[], request.step_limit).err(),
        })
        .collect();
    let has_succeeded = reports.iter().all(|report| report.stop.is_none());
    let standard_output = if request.as_json {
        let tests = tests_as_json(&program, sources, &reports);
        as_json_line(request.command, has_succeeded, Vec::new(), Some(tests))
    } else {
        tests_as_text(&program, sources, &reports)
    };
    Ok(succeeded_when(has_succeeded, standard_output))
}

fn refused(
    request: &Request,
    sources: &SourceSet,
    diagnostics: &[diagnostics::Diagnostic],
) -> Answer {
    let standard_output = if request.as_json {
        let tests = (request.command == Command::Test).then(Vec::new);
        let diagnostics = diagnostics_as_json(sources, diagnostics);
        as_json_line(request.command, false, diagnostics, tests)
    } else {
        let mut text: String = diagnostics
            .iter()
            .map(|diagnostic| diagnostics::render_text(sources, diagnostic))
            .collect();
        text.push_str(&counted(diagnostics.len(), "error"));
        if request.command == Command::Test {
            text.push_str(", no test was run");
        }
        text.push('\n');
        text
    };
    succeeded_when(false, standard_output)
}

fn succeeded_when(has_succeeded: bool, standard_output: String) -> Answer {
    Answer {
        standard_output,
        standard_error: String::new(),
        exit_code: if has_succeeded { 0 } else { NOT_SUCCEEDED },
    }
}

fn as_json_line(
    command: Command,
    has_succeeded: bool,
    diagnostics: Vec<Json>,
    tests: Option<Vec<Json>>,
) -> String {
    let mut members = vec![
        ("version", Json::Number(JSON_VERSION)),
        ("command", Json::text(command.name())),
        ("succeeded", Json::Boolean(has_succeeded)),
        ("diagnostics", Json::Array(diagnostics)),
    ];
    members.extend(tests.map(|tests| ("tests", Json::Array(tests))));
    format!("{}\n", Json::Object(members))
}

fn failure_as_text(message: &str) -> Answer {
    Answer {
        standard_output: String::new(),
        standard_error: format!("nerez: {message}"),
        exit_code: CANNOT_RUN,
    }
}

fn failure_as_json(command: Option<Command>, message: &str) -> Answer {
    let command = command.map_or(Json::Null, |command| Json::text(command.name()));
    let object = Json::Object(vec![
        ("version", Json::Number(JSON_VERSION)),
        ("command", command),
        ("succeeded", Json::Boolean(false)),
        ("error", Json::text(message)),
        ("diagnostics", Json::Array(Vec::new())),
    ]);
    Answer {
        standard_output: format!("{object}\n"),
        standard_error: String::new(),
        exit_code: CANNOT_RUN,
    }
}

fn counted(count: usize, noun: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{plural}")
}
