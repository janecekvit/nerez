//! Diagnostics and results of tests as text and as JSON.

use crate::diagnostics::{Diagnostic, render_excerpt, render_place};
use crate::intermediate::Program;
use crate::interpreter::{ActiveCall, Stop, StopReason};
use crate::json::Json;
use crate::source::{Position, SourceRange, SourceSet};
use std::fmt::Write;

/// Endless recursion has thousands of calls; the first and the last ones say enough.
const SHOWN_CALLS_AT_EACH_END: usize = 10;

pub struct TestReport<'program> {
    pub name: &'program str,
    pub name_range: SourceRange,
    /// Why the test did not pass.
    pub stop: Option<Stop>,
}

fn outcome(stop: Option<&Stop>) -> &'static str {
    match stop.map(|stop| &stop.reason) {
        None => "passed",
        Some(StopReason::AssertionFailed { .. }) => "failed",
        Some(_) => "stopped",
    }
}

/// The innermost calls, the number of calls that are left out, and the outermost calls.
fn shortened(calls: &[ActiveCall]) -> (&[ActiveCall], usize, &[ActiveCall]) {
    if calls.len() <= 2 * SHOWN_CALLS_AT_EACH_END {
        return (calls, 0, &[]);
    }
    let (innermost, rest) = calls.split_at(SHOWN_CALLS_AT_EACH_END);
    let (omitted, outermost) = rest.split_at(rest.len() - SHOWN_CALLS_AT_EACH_END);
    (innermost, omitted.len(), outermost)
}

/// Shows the tests that did not pass and counts all.
pub fn tests_as_text(program: &Program, sources: &SourceSet, reports: &[TestReport]) -> String {
    let mut text = String::new();
    for report in reports {
        let Some(stop) = &report.stop else {
            continue;
        };
        let place = render_place(sources, stop.range);
        let outcome = outcome(Some(stop));
        writeln!(
            text,
            "{place}: test {:?} {outcome}: {}",
            report.name, stop.reason
        )
        .unwrap();
        text.push_str(&render_excerpt(sources, stop.range));
        if let StopReason::AssertionFailed {
            compared: Some((left, right)),
        } = &stop.reason
        {
            writeln!(text, "  left: {left}\n  right: {right}").unwrap();
        }
        let calls_as_text = |calls: &[ActiveCall]| -> String {
            calls
                .iter()
                .map(|call| {
                    let name = &program.functions[call.function.0].name;
                    let place = render_place(sources, call.range);
                    format!("  in `{name}`, called at {place}\n")
                })
                .collect()
        };
        let (innermost, omitted, outermost) = shortened(&stop.calls);
        text.push_str(&calls_as_text(innermost));
        if omitted > 0 {
            writeln!(text, "  ... {omitted} calls omitted").unwrap();
        }
        text.push_str(&calls_as_text(outermost));
    }
    let count = |expected: &str| {
        reports
            .iter()
            .filter(|report| outcome(report.stop.as_ref()) == expected)
            .count()
    };

    writeln!(
        text,
        "{}: {} passed, {} failed, {} stopped",
        counted(reports.len(), "test"),
        count("passed"),
        count("failed"),
        count("stopped")
    )
    .unwrap();
    text
}

/// The count with its noun, such as `1 error` or `2 errors`.
pub fn counted(count: usize, noun: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{plural}")
}

pub fn tests_as_json(program: &Program, sources: &SourceSet, reports: &[TestReport]) -> Vec<Json> {
    reports
        .iter()
        .map(|report| test_as_json(program, sources, report))
        .collect()
}

fn test_as_json(program: &Program, sources: &SourceSet, report: &TestReport) -> Json {
    let file = &sources[report.name_range.file];
    let line = file.position(report.name_range.start).line;
    let mut members = vec![
        ("name", Json::text(report.name)),
        ("file", Json::text(file.path())),
        ("line", Json::Number(line)),
        ("outcome", Json::text(outcome(report.stop.as_ref()))),
    ];
    if let Some(stop) = &report.stop {
        members.push(("message", Json::text(stop.reason.to_string())));
        members.push(("place", Json::Object(place_as_json(sources, stop.range))));
        if let StopReason::AssertionFailed {
            compared: Some((left, right)),
        } = &stop.reason
        {
            members.push(("left", Json::text(left.to_string())));
            members.push(("right", Json::text(right.to_string())));
        }
        let (innermost, omitted, outermost) = shortened(&stop.calls);
        let calls = innermost
            .iter()
            .chain(outermost)
            .map(|call| {
                let name = &program.functions[call.function.0].name;
                let mut members = vec![("function", Json::text(name))];
                members.extend(place_as_json(sources, call.range));
                Json::Object(members)
            })
            .collect();
        members.push(("calls", Json::Array(calls)));
        if omitted > 0 {
            members.push(("calls_omitted", Json::Number(omitted)));
        }
    }
    Json::Object(members)
}

pub fn diagnostics_as_json(sources: &SourceSet, diagnostics: &[Diagnostic]) -> Vec<Json> {
    diagnostics
        .iter()
        .map(|diagnostic| diagnostic_as_json(sources, diagnostic))
        .collect()
}

fn diagnostic_as_json(sources: &SourceSet, diagnostic: &Diagnostic) -> Json {
    let mut members = vec![
        ("code", Json::text(diagnostic.code.text())),
        ("message", Json::text(&diagnostic.message)),
        ("reason", Json::text(&diagnostic.reason)),
    ];
    members.extend(place_as_json(sources, diagnostic.range));
    let related = diagnostic
        .related
        .iter()
        .map(|related| {
            let mut members = vec![("message", Json::text(&related.message))];
            members.extend(place_as_json(sources, related.range));
            Json::Object(members)
        })
        .collect();
    members.push(("related", Json::Array(related)));
    if !diagnostic.edits.is_empty() {
        let edits = diagnostic
            .edits
            .iter()
            .map(|edit| {
                let mut members = place_as_json(sources, edit.range);
                members.push(("replacement", Json::text(&edit.replacement)));
                Json::Object(members)
            })
            .collect();
        members.push(("edits", Json::Array(edits)));
    }
    Json::Object(members)
}

/// The members `file` and `range`.
fn place_as_json(sources: &SourceSet, range: SourceRange) -> Vec<(&'static str, Json)> {
    let file = &sources[range.file];
    let as_json = |position: Position| {
        Json::Object(vec![
            ("line", Json::Number(position.line)),
            ("column", Json::Number(position.column)),
            ("offset", Json::Number(position.offset)),
        ])
    };
    let range = Json::Object(vec![
        ("start", as_json(file.position(range.start))),
        ("end", as_json(file.position(range.end))),
    ]);
    vec![("file", Json::text(file.path())), ("range", range)]
}
