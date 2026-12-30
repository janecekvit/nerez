use nerez::diagnostics::{Diagnostic, sort};
use nerez::on_compiler_stack;
use nerez::parser::{NESTING_LIMIT, parse};
use nerez::source::{FileIndex, SourceFile, SourceSet};
use nerez::syntax_tree::{Expression, ExpressionKind, Program, StatementKind};
use nerez::values::LogicOperator;

fn parse_text(text: &str) -> (Program, Vec<Diagnostic>) {
    on_compiler_stack(|| {
        let mut program = Program::default();
        let mut diagnostics = Vec::new();
        parse(FileIndex(0), text, &mut program, &mut diagnostics);
        sort(&mut diagnostics);
        (program, diagnostics)
    })
    .unwrap()
}

/// The codes with their places, such as `N0201 1:4`.
fn refusals(text: &str) -> Vec<String> {
    let sources = SourceSet::from_files(vec![SourceFile::new("a.nz", text)]);
    parse_text(text)
        .1
        .iter()
        .map(|diagnostic| {
            let position = sources[FileIndex(0)].position(diagnostic.range.start);
            format!(
                "{} {}:{}",
                diagnostic.code.text(),
                position.line,
                position.column
            )
        })
        .collect()
}

fn in_function(statements: &str) -> String {
    format!("void run() {{\n{statements}\n}}")
}

fn grouped(expression: &Expression) -> String {
    match &expression.kind {
        ExpressionKind::Integer(value) => value.to_string(),
        ExpressionKind::Float(value) => format!("{value:?}"),
        ExpressionKind::Boolean(value) => value.to_string(),
        ExpressionKind::Name(name) => name.clone(),
        ExpressionKind::Negate(operand) => format!("(-{})", grouped(operand)),
        ExpressionKind::Not(operand) => format!("(!{})", grouped(operand)),
        ExpressionKind::Arithmetic { first, rest } => {
            rest.iter().fold(grouped(first), |left, step| {
                format!("({left} {} {})", step.operator, grouped(&step.operand))
            })
        }
        ExpressionKind::Comparison {
            operator,
            left,
            right,
            ..
        } => format!("({} {operator} {})", grouped(left), grouped(right)),
        ExpressionKind::Logic { operator, operands } => {
            let separator = match operator {
                LogicOperator::And => " && ",
                LogicOperator::Or => " || ",
            };
            let operands: Vec<_> = operands.iter().map(grouped).collect();
            format!("({})", operands.join(separator))
        }
        ExpressionKind::Call {
            function,
            arguments,
        } => {
            let arguments: Vec<_> = arguments.iter().map(grouped).collect();
            format!("{}({})", function.text, arguments.join(", "))
        }
        ExpressionKind::Conversion { target, arguments } => {
            let arguments: Vec<_> = arguments.iter().map(grouped).collect();
            format!("{target}({})", arguments.join(", "))
        }
        ExpressionKind::Invalid => "invalid".to_string(),
    }
}

#[test]
fn operators_have_the_precedence_of_cpp() {
    let expressions = [
        ("a + b * c", "(a + (b * c))"),
        ("a - b - c % d", "((a - b) - (c % d))"),
        ("(a + b) * -c", "((a + b) * (-c))"),
        (
            "a < b + 1 && !c || d == e",
            "(((a < (b + 1)) && (!c)) || (d == e))",
        ),
        ("a || b && c || d", "(a || (b && c) || d)"),
        ("(a < b) == c", "((a < b) == c)"),
        ("-9223372036854775808", "-9223372036854775808"),
        ("a - -1", "(a - -1)"),
        ("- -1", "(--1)"),
        ("f(a, int(b), 1.5)", "f(a, int(b), 1.5)"),
        ("f() + float(1)", "(f() + float(1))"),
    ];
    for (text, expected) in expressions {
        let (program, diagnostics) = parse_text(&in_function(&format!("assert {text};")));
        assert_eq!(diagnostics, [], "{text}");
        let statement = &program.functions[0].body.block.statements[0];
        let StatementKind::Assert(expression) = &statement.kind else {
            panic!("{statement:?}");
        };
        assert_eq!(grouped(expression), expected);
    }
}

#[test]
fn all_statements_are_read() {
    let program = parse_text(
        "int f(int a, byte b) {
            mut auto x = 1;
            x = 2; x += 3; x++; --x;
            if (x > 1) x = 1; else if (x > 2) { } else x = 3;
            while (true) break;
            for (mut int i = 0; i < 3; i++) continue;
            for (;;) { }
            f(1, 2);
            { return x; }
        }
        test \"name\" { return; }",
    );

    assert_eq!(program.1, []);
    assert_eq!(program.0.functions[0].body.block.statements.len(), 11);
    assert_eq!(program.0.functions[0].parameters.len(), 2);
    assert_eq!(program.0.tests[0].name, "name");
}

#[test]
fn one_mistake_gives_one_diagnostic() {
    let statements: &[(&str, &[&str])] = &[
        ("int x = 1\nint y = 2;", &["N0201 2:10"]),
        ("int x = 1", &["N0201 2:10"]),
        ("return 1 2;", &["N0201 2:10"]),
        ("int x = (1 + 2;", &["N0201 2:15"]),
        ("int x = f(1, );", &["N0201 2:14"]),
        ("if (x y) { return; } else { return; }", &["N0201 2:7"]),
        ("if x { return; }", &["N0201 2:4"]),
        ("while (x\n{ return; }", &["N0201 3:1"]),
        ("for (int i = 0, i < 3; i++) { return; }", &["N0204 2:15"]),
        ("for (int i = 0; i < 3) { return; }", &["N0201 2:22"]),
        ("for (auto x : xs) { return; }", &["N0203 2:13"]),
        ("else { return; }", &["N0201 2:1"]),
        ("return;;", &["N0201 2:8"]),
        ("if (x);", &["N0201 2:7"]),
        ("int x;", &["N0207 2:5"]),
        ("int x = 1, y = 2;", &["N0204 2:10"]),
        ("int x(5);", &["N0201 2:6"]),
        ("const int x = 1;", &["N0204 2:1"]),
        ("int const x = 1;", &["N0204 2:5"]),
        ("double x = 1.0;", &["N0304 2:1"]),
        ("unsigned long long int x = 1;", &["N0304 2:1"]),
        ("int* x = 1;", &["N0204 2:4"]),
        ("bool x = a < b < c;", &["N0205 2:16"]),
        ("bool x = a == b != c;", &["N0205 2:17"]),
        ("x = y = 1;", &["N0206 2:7"]),
        ("if (x = 1) { return; }", &["N0206 2:7"]),
        ("x = y++;", &["N0206 2:6"]),
        ("x = ++y;", &["N0206 2:5"]),
        ("f() = 1;", &["N0208 2:1"]),
        ("5++;", &["N0208 2:1"]),
        ("++f();", &["N0208 2:3"]),
        ("x = y ? 1 : 2;", &["N0204 2:7"]),
        ("x = f()?;", &["N0203 2:8"]),
        ("x = (int)y;", &["N0204 2:5"]),
        ("x = (double)(y + 1);", &["N0204 2:5"]),
        ("x = static_cast<int>(y);", &["N0204 2:5"]),
        ("string text = \"a\";", &["N0203 2:1"]),
        ("vector<vector<int>> x;", &["N0203 2:1"]),
        ("x = \"a\";", &["N0203 2:5"]),
        ("print(\"a\", 1);", &["N0203 2:1"]),
        ("x = values[1];", &["N0203 2:11"]),
        ("std::cout << 1;", &["N0203 2:4"]),
        ("x = a & b;", &["N0203 2:7"]),
        ("x = move y;", &["N0203 2:5"]),
        ("f(mut y);", &["N0203 2:3"]),
        ("match (x) { a: 1, b: 2 }\nreturn;", &["N0203 2:1"]),
        ("int x = match (x) { a: 1, b: 2 };", &["N0203 2:9"]),
        (
            "switch (x) { case 1: return; default: break; }",
            &["N0204 2:1"],
        ),
        ("do { return; } while (x);", &["N0204 2:1"]),
        ("int view = 1;", &["N0203 2:5"]),
        ("int if = 1;", &["N0201 2:5"]),
        ("int x = 010;", &["N0104 2:9"]),
        ("int x = 1 @ 2;", &["N0101 2:11"]),
        ("int x = -9223372036854775809;", &["N0105 2:10"]),
        ("int x = 9223372036854775808;", &["N0105 2:9"]),
        (
            "int x = (1 2);\nint y = (1 2);",
            &["N0201 2:12", "N0201 3:12"],
        ),
    ];
    for (text, expected) in statements {
        assert_eq!(refusals(&in_function(text)), *expected, "{text}");
    }
}

#[test]
fn a_mistake_at_the_top_level_gives_one_diagnostic() {
    let good = "\nvoid good() { return 1 2; }";
    let texts: &[(&str, &[&str])] = &[
        ("int total = 1;", &["N0203 1:5"]),
        ("mut int total = 1;", &["N0203 1:1"]),
        ("struct point\n{\n int x;\n};", &["N0203 1:1"]),
        ("enum color { red }", &["N0203 1:1"]),
        ("class point { int f() { } };", &["N0204 1:1"]),
        ("int add(int a, int b);", &["N0204 1:1"]),
        ("add(int a) { }", &["N0201 1:4"]),
        ("void f(int) { }", &["N0201 1:11"]),
        ("void f(mut int a) { }", &["N0203 1:8"]),
        (
            "void f(string a, vector<int> b) { }",
            &["N0203 1:8", "N0203 1:18"],
        ),
        ("void f(const int& a) { }", &["N0204 1:8", "N0204 1:17"]),
        ("string f() { }", &["N0203 1:1"]),
        ("int f() fails { return 1; }", &["N0203 1:9"]),
        ("void f() return; }", &["N0201 1:10"]),
        ("void f() { };", &["N0201 1:13"]),
        (
            "void f() { if (a) { } }\nreturn;\nint x = 1;\n}",
            &["N0201 4:1"],
        ),
        ("void f() { if (a) { return; }", &["N0201 2:1"]),
        ("test \"a\" { while (a) {", &["N0201 2:1"]),
        ("test name { }", &["N0201 1:6"]),
        ("test \"name { \nassert true; }", &["N0103 1:6"]),
        ("x = 1;", &["N0201 1:3"]),
        ("}", &["N0201 1:1"]),
        ("#include <a>", &["N0204 1:1"]),
    ];
    for (text, expected) in texts {
        let line = text.lines().count() + 1;
        let mut expected: Vec<_> = expected.iter().map(|place| (*place).to_string()).collect();
        expected.push(format!("N0201 {line}:24"));
        assert_eq!(refusals(&format!("{text}{good}")), expected, "{text}");
    }
}

#[test]
fn an_unfinished_file_gives_one_diagnostic() {
    for text in [
        "void f() {",
        "void f() { if (a) {",
        "void f() { int x = 1",
        "void f(",
        "/*",
        "int",
    ] {
        assert_eq!(refusals(text).len(), 1, "{text}");
    }
}

#[test]
fn nesting_has_a_limit() {
    let nested = |levels: usize| {
        in_function(&format!(
            "return {}1{};",
            "(".repeat(levels),
            ")".repeat(levels)
        ))
    };

    assert_eq!(refusals(&nested(NESTING_LIMIT)), [""; 0]);
    assert_eq!(refusals(&nested(NESTING_LIMIT + 1)), ["N0202 2:264"]);
    assert_eq!(refusals(&nested(10_000)), ["N0202 2:264"]);
    for (open, middle, close) in [
        ("{", "", "}"),
        ("if (a) ", "return;", ""),
        ("while (a) {", "", "}"),
        ("- ", "1;", ""),
        ("f(", "", ")"),
        ("(int)", "1;", ""),
    ] {
        let text = format!("{}{middle}{}", open.repeat(10_000), close.repeat(10_000));
        let refusals = refusals(&in_function(&text));
        let too_deep = refusals
            .iter()
            .filter(|refusal| refusal.starts_with("N0202"))
            .count();
        assert_eq!(too_deep, 1, "{open}");
    }
}

#[test]
fn long_flat_programs_have_no_limit() {
    let terms = "1 + ".repeat(100_000);
    let branches = "if (a) { } else ".repeat(10_000);

    assert_eq!(
        refusals(&in_function(&format!("return {terms}1;"))),
        [""; 0]
    );
    assert_eq!(refusals(&in_function(&format!("{branches}{{ }}"))), [""; 0]);
}

#[test]
fn a_word_that_is_taken_says_so_when_it_is_used_as_a_name() {
    let names = [
        ("int view = 1;", "`view` cannot be a name", "reserved"),
        ("int byte = 1;", "`byte` cannot be a name", "type"),
        ("int while = 1;", "`while` cannot be a name", "statement"),
        ("int class = 1;", "`class` cannot be a name", "C++"),
    ];
    for (text, message, reason) in names {
        let diagnostics = parse_text(&in_function(text)).1;
        assert_eq!(diagnostics.len(), 1, "{text}");
        assert_eq!(diagnostics[0].message, message);
        assert!(diagnostics[0].reason.contains(reason), "{diagnostics:?}");
        assert!(diagnostics[0].reason.contains("choose another name"));
    }
}
