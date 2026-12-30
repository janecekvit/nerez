//! Tests of the built binary.

mod json_reader;

use json_reader::{JsonValue, read};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const TWO_TESTS: &str = "\
int half(int value) { return 100 / value; }

test \"passes\" { assert half(50) == 2; }

test \"fails\" { assert half(20) == 4; }

test \"stops\"
{
\tassert half(0) == 1;
}
";

struct Directory {
    path: PathBuf,
}

impl Directory {
    /// The name shows that a path can have spaces and other than ASCII letters.
    fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("příkaz řádku {name}"));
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

    fn run(&self, arguments: &[&str]) -> Answer {
        let output = Command::new(env!("CARGO_BIN_EXE_nerez"))
            .args(arguments)
            .current_dir(&self.path)
            .output()
            .unwrap();
        Answer::new(output)
    }
}

struct Answer {
    exit_code: i32,
    standard_output: String,
    standard_error: String,
}

impl Answer {
    fn new(output: Output) -> Self {
        Self {
            exit_code: output.status.code().unwrap(),
            standard_output: String::from_utf8(output.stdout).unwrap(),
            standard_error: String::from_utf8(output.stderr).unwrap(),
        }
    }

    fn json(&self) -> JsonValue {
        read(&self.standard_output)
    }
}

fn boolean(value: bool) -> JsonValue {
    JsonValue::Boolean(value)
}

/// The place as `line:column+offset` of its start and end.
fn shown_range(range: &JsonValue) -> String {
    let shown = |end: &str| {
        let position = range.get(end);
        format!(
            "{}:{}+{}",
            position.get("line").number(),
            position.get("column").number(),
            position.get("offset").number()
        )
    };
    format!("{} {}", shown("start"), shown("end"))
}

#[test]
fn check_accepts_a_right_program() {
    let directory = Directory::new("right");
    directory.write("a.nz", TWO_TESTS);
    directory.write("inner/b.nz", "void nothing() { }");

    let text = directory.run(&["check"]);
    assert_eq!(text.exit_code, 0);
    assert_eq!(text.standard_output, "no errors in 2 files\n");
    assert_eq!(text.standard_error, "");

    let json = directory.run(&["check", "--json"]);
    assert_eq!(json.exit_code, 0);
    assert_eq!(
        json.standard_output,
        "{\"version\":1,\"command\":\"check\",\"succeeded\":true,\"diagnostics\":[]}\n"
    );
}

#[test]
fn check_reports_all_mistakes_in_the_order_of_files_and_places() {
    let directory = Directory::new("mistakes");
    directory.write("b.nz", "void b() { int x = 1.5; bool y = 2; }");
    directory.write(
        "a/žluť.nz",
        "void a()\r\n{\r\n\t/* ž */ float x = 1;\r\n}\r\n",
    );

    let text = directory.run(&["check", "."]);
    assert_eq!(text.exit_code, 1);
    assert!(
        text.standard_output.starts_with(
            "a/žluť.nz:3:20: error N0301: expected `float`, found `int`\n\
             \x20   \t/* ž */ float x = 1;\n\
             \x20   \t                  ^\n"
        ),
        "{}",
        text.standard_output
    );
    assert!(text.standard_output.ends_with("\n3 errors\n"));

    let json = directory.run(&["check", "--json", "."]).json();
    assert_eq!(json.get("version").number(), 1);
    assert_eq!(json.get("succeeded"), &boolean(false));
    let diagnostics = json.get("diagnostics").elements();
    let places: Vec<_> = diagnostics
        .iter()
        .map(|diagnostic| {
            let range = shown_range(diagnostic.get("range"));
            format!("{} {range}", diagnostic.get("file").text())
        })
        .collect();
    assert_eq!(
        places,
        [
            "a/žluť.nz 3:20+33 3:21+34",
            "b.nz 1:20+19 1:23+22",
            "b.nz 1:34+33 1:35+34"
        ]
    );
    let first = &diagnostics[0];
    assert_eq!(first.get("code").text(), "N0301");
    assert_eq!(first.get("message").text(), "expected `float`, found `int`");
    assert!(!first.get("reason").text().is_empty());
    assert_eq!(first.get("related").elements(), []);
    let edit = &first.get("edits").elements()[0];
    assert_eq!(edit.get("file").text(), "a/žluť.nz");
    assert_eq!(edit.get("replacement").text(), "1.0");
    assert_eq!(edit.get("range"), first.get("range"));
    assert_eq!(diagnostics[1].find("edits"), None);
}

#[test]
fn related_places_have_their_file() {
    let directory = Directory::new("related");
    directory.write("a.nz", "void same() { }");
    directory.write("b.nz", "void same() { }");

    let json = directory.run(&["check", "--json"]).json();

    let diagnostic = &json.get("diagnostics").elements()[0];
    assert_eq!(diagnostic.get("file").text(), "b.nz");
    let related = &diagnostic.get("related").elements()[0];
    assert_eq!(related.get("file").text(), "a.nz");
    assert_eq!(related.get("message").text(), "it is declared here");
    assert_eq!(shown_range(related.get("range")), "1:6+5 1:10+9");
}

#[test]
fn test_reports_what_did_not_pass() {
    let directory = Directory::new("tests");
    directory.write("a.nz", TWO_TESTS);

    let answer = directory.run(&["test", "a.nz"]);

    assert_eq!(answer.exit_code, 1);
    assert_eq!(answer.standard_error, "");
    assert_eq!(
        answer.standard_output,
        "\
a.nz:5:16: test \"fails\" failed: the assertion does not hold
    test \"fails\" { assert half(20) == 4; }
                   ^^^^^^^^^^^^^^^^^^^^^
  left: 5
  right: 4
a.nz:1:30: test \"stops\" stopped: division by zero: 100 / 0
    int half(int value) { return 100 / value; }
                                 ^^^^^^^^^^^
  in `half`, called at a.nz:9:9
3 tests: 1 passed, 1 failed, 1 stopped
"
    );
}

#[test]
fn test_gives_every_outcome_as_json() {
    let directory = Directory::new("outcomes");
    directory.write("a.nz", TWO_TESTS);

    let answer = directory.run(&["test", "--json"]);

    assert_eq!(answer.exit_code, 1);
    let json = answer.json();
    assert_eq!(json.get("command").text(), "test");
    assert_eq!(json.get("succeeded"), &boolean(false));
    assert_eq!(json.get("diagnostics").elements(), []);
    let [passed, failed, stopped] = json.get("tests").elements() else {
        panic!("{json:?}");
    };
    assert_eq!(passed.names(), ["name", "file", "line", "outcome"]);
    assert_eq!(passed.get("name").text(), "passes");
    assert_eq!(passed.get("file").text(), "a.nz");
    assert_eq!(passed.get("line").number(), 3);
    assert_eq!(passed.get("outcome").text(), "passed");

    assert_eq!(failed.get("outcome").text(), "failed");
    assert_eq!(failed.get("message").text(), "the assertion does not hold");
    assert_eq!(failed.get("left").text(), "5");
    assert_eq!(failed.get("right").text(), "4");
    assert_eq!(failed.get("calls").elements(), []);

    assert_eq!(stopped.get("outcome").text(), "stopped");
    assert_eq!(stopped.get("line").number(), 7);
    assert_eq!(stopped.find("left"), None);
    assert_eq!(stopped.get("place").get("file").text(), "a.nz");
    assert_eq!(
        shown_range(stopped.get("place").get("range")),
        "1:30+29 1:41+40"
    );
    let call = &stopped.get("calls").elements()[0];
    assert_eq!(call.get("function").text(), "half");
    assert_eq!(call.get("file").text(), "a.nz");
    assert!(shown_range(call.get("range")).starts_with("9:9+"));
}

#[test]
fn test_runs_nothing_when_the_program_is_wrong() {
    let directory = Directory::new("wrong");
    directory.write("a.nz", "test \"name\" { assert 1; }");

    let text = directory.run(&["test"]);
    assert_eq!(text.exit_code, 1);
    assert!(text.standard_output.contains("error N0301"));
    assert!(
        text.standard_output
            .ends_with("\n1 error, no test was run\n")
    );

    let json = directory.run(&["test", "--json"]).json();
    assert_eq!(json.get("diagnostics").elements().len(), 1);
    assert_eq!(json.get("tests").elements(), []);
}

#[test]
fn a_program_without_tests_passes() {
    let directory = Directory::new("no tests");
    directory.write("a.nz", "void nothing() { }");

    let answer = directory.run(&["test"]);

    assert_eq!(answer.exit_code, 0);
    assert_eq!(
        answer.standard_output,
        "0 tests: 0 passed, 0 failed, 0 stopped\n"
    );
}

#[test]
fn a_long_list_of_calls_is_cut_in_the_middle() {
    let directory = Directory::new("recursion");
    directory.write(
        "a.nz",
        "int endless(int value) { return endless(value) + 1; }
int start() { return endless(1); }
test \"deep\" { assert start() == 1; }",
    );

    let text = directory.run(&["test"]);
    assert_eq!(text.exit_code, 1);
    assert_eq!(text.standard_output.lines().count(), 3 + 21 + 1);
    assert!(
        text.standard_output
            .contains("\n  ... 9980 calls omitted\n")
    );

    let json = directory.run(&["test", "--json"]).json();
    let test = &json.get("tests").elements()[0];
    let calls = test.get("calls").elements();
    assert_eq!(calls.len(), 20);
    assert_eq!(calls[0].get("function").text(), "endless");
    assert_eq!(calls[19].get("function").text(), "start");
    assert_eq!(test.get("calls_omitted").number(), 9980);
}

#[test]
fn the_step_limit_can_be_changed() {
    let directory = Directory::new("steps");
    directory.write(
        "a.nz",
        "test \"counts\" { for (mut int index = 0; index < 100; index++) { } }",
    );

    assert_eq!(directory.run(&["test"]).exit_code, 0);
    let answer = directory.run(&["test", "--step-limit", "50", "a.nz"]);
    assert_eq!(answer.exit_code, 1);
    let message = "stopped: the test needs more than 50 steps";
    assert!(answer.standard_output.contains(message));
}

#[test]
fn a_command_that_cannot_run_ends_with_2() {
    let directory = Directory::new("cannot run");
    directory.write("empty/readme.txt", "");
    directory.write("binary/a.nz", b"\xff");
    directory.write("a.nz", "");
    let cases: &[(&[&str], &str)] = &[
        (&[], "no command"),
        (&["build"], "unknown command `build`"),
        (&["check", "--fast"], "unknown option `--fast`"),
        (&["check", "a.nz", "b.nz"], "more than one path"),
        (
            &["check", "--step-limit", "5"],
            "`--step-limit` belongs to `nerez test`",
        ),
        (&["test", "--step-limit"], "`--step-limit` needs a number"),
        (
            &["test", "--step-limit", "0"],
            "`--step-limit` needs a number",
        ),
        (
            &["test", "--step-limit", "-1"],
            "`--step-limit` needs a number",
        ),
        (
            &["test", "--step-limit", "many"],
            "`--step-limit` needs a number",
        ),
        (&["check", "missing"], "`missing` does not exist"),
        (&["check", "missing.nz"], "`missing.nz` does not exist"),
        (&["check", ""], "`` does not exist"),
        (&["check", "empty"], "there is no `.nz` file under `empty`"),
        (&["check", "empty/readme.txt"], "is not a `.nz` file"),
        (&["test", "binary"], "is not valid UTF-8 at byte 0"),
    ];
    for (arguments, message) in cases {
        let text = directory.run(arguments);
        assert_eq!(text.exit_code, 2, "{arguments:?}");
        assert_eq!(text.standard_output, "", "{arguments:?}");
        assert!(
            text.standard_error.contains(message),
            "{arguments:?}: {}",
            text.standard_error
        );

        let mut with_json = vec!["--json"];
        with_json.extend(*arguments);
        let answer = directory.run(&with_json);
        assert_eq!(answer.exit_code, 2, "{with_json:?}");
        assert_eq!(answer.standard_error, "", "{with_json:?}");
        let json = answer.json();
        assert_eq!(json.get("succeeded"), &boolean(false));
        assert!(json.get("error").text().contains(message), "{json:?}");
    }
    let usage = directory.run(&[]).standard_error;
    assert!(usage.contains("nerez check [path] [--json]"), "{usage}");
}

#[test]
fn paths_with_spaces_and_czech_letters_work() {
    let directory = Directory::new("cesty");
    directory.write("můj program/součet čísel.nz", TWO_TESTS);

    let by_directory = directory.run(&["check", "můj program"]);
    assert_eq!(by_directory.exit_code, 0, "{}", by_directory.standard_error);
    let by_file = directory.run(&["test", "můj program/součet čísel.nz", "--json"]);
    let json = by_file.json();
    assert_eq!(
        json.get("tests").elements()[0].get("file").text(),
        "součet čísel.nz"
    );
}
