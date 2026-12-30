use nerez::intermediate::Program;
use nerez::interpreter::{CALL_DEPTH_LIMIT, StopReason, run};
use nerez::source::{SourceFile, SourceSet};
use nerez::typed_tree::FunctionIndex;
use nerez::values::Value;
use nerez::{compile, on_compiler_stack};

const EDGE_INTEGERS: [i64; 15] = [
    i64::MIN,
    i64::MIN + 1,
    i64::MIN / 2,
    -256,
    -2,
    -1,
    0,
    1,
    2,
    255,
    256,
    3_037_000_500,
    i64::MAX / 2 + 1,
    i64::MAX - 1,
    i64::MAX,
];

const EDGE_BYTES: [u8; 6] = [0, 1, 127, 128, 254, 255];

const EDGE_FLOATS: [f64; 22] = [
    f64::NEG_INFINITY,
    f64::MIN,
    -9_223_372_036_854_777_856.0,
    -9_223_372_036_854_775_808.0,
    -256.5,
    -1.0,
    -0.999,
    -0.0,
    0.0,
    f64::MIN_POSITIVE,
    0.999,
    1.0,
    255.0,
    255.999,
    256.0,
    9_007_199_254_740_993.0,
    9_223_372_036_854_774_784.0,
    9_223_372_036_854_775_808.0,
    f64::MAX,
    f64::INFINITY,
    f64::NAN,
    0.1,
];

const LIMIT: u64 = 1000;

type CheckedOperation = fn(i64, i64) -> Option<i64>;
type CheckedFunction = fn(i64) -> Option<i64>;
type FloatOperation = fn(f64, f64) -> f64;
type Comparison<Number> = fn(Number, Number) -> bool;

fn compiled(text: &str) -> Program {
    let sources = SourceSet::from_files(vec![SourceFile::new("a.nz", text)]);
    on_compiler_stack(|| compile(&sources)).unwrap().unwrap()
}

/// The value of a function, or `None` when it stops.
fn value_of(program: &Program, arguments: &[Value]) -> Option<Value> {
    run(program, FunctionIndex(0), arguments, LIMIT)
        .ok()
        .flatten()
}

fn assert_same(found: Option<Value>, expected: Option<Value>, text: &str) {
    let is_same = match (found, expected) {
        (Some(Value::Float(found)), Some(Value::Float(expected))) => {
            found.to_bits() == expected.to_bits() || (found.is_nan() && expected.is_nan())
        }
        _ => found == expected,
    };
    assert!(is_same, "{text}: found {found:?}, expected {expected:?}");
}

#[test]
fn arithmetic_on_int_agrees_with_the_checked_operations_of_rust() {
    let operators: [(&str, CheckedOperation); 5] = [
        ("+", i64::checked_add),
        ("-", i64::checked_sub),
        ("*", i64::checked_mul),
        ("/", i64::checked_div),
        ("%", i64::checked_rem),
    ];
    for (operator, expected) in operators {
        let direct = compiled(&format!(
            "int f(int left, int right) {{ return left {operator} right; }}"
        ));
        let compound = compiled(&format!(
            "int f(int left, int right)
            {{ mut int value = left; value {operator}= right; return value; }}"
        ));
        for left in EDGE_INTEGERS {
            for right in EDGE_INTEGERS {
                let arguments = [Value::Int(left), Value::Int(right)];
                let expected = expected(left, right).map(Value::Int);
                let text = format!("{left} {operator} {right}");
                assert_same(value_of(&direct, &arguments), expected, &text);
                assert_same(value_of(&compound, &arguments), expected, &text);
            }
        }
    }
}

#[test]
fn one_operand_on_int_agrees_with_the_checked_operations_of_rust() {
    let functions: [(&str, CheckedFunction); 3] = [
        ("int f(int value) { return -value; }", i64::checked_neg),
        (
            "int f(int value) { mut int copy = value; copy++; return copy; }",
            |value| value.checked_add(1),
        ),
        (
            "int f(int value) { mut int copy = value; copy--; return copy; }",
            |value| value.checked_sub(1),
        ),
    ];
    for (text, expected) in functions {
        let program = compiled(text);
        for value in EDGE_INTEGERS {
            assert_same(
                value_of(&program, &[Value::Int(value)]),
                expected(value).map(Value::Int),
                &format!("{text} with {value}"),
            );
        }
    }
}

#[test]
fn arithmetic_on_byte_is_arithmetic_on_int() {
    for (operator, expected) in [
        ("+", i64::checked_add as CheckedOperation),
        ("-", i64::checked_sub),
        ("*", i64::checked_mul),
        ("/", i64::checked_div),
        ("%", i64::checked_rem),
    ] {
        let program = compiled(&format!(
            "int f(byte left, byte right) {{ return left {operator} right; }}"
        ));
        for left in EDGE_BYTES {
            for right in EDGE_BYTES {
                assert_same(
                    value_of(&program, &[Value::Byte(left), Value::Byte(right)]),
                    expected(left.into(), right.into()).map(Value::Int),
                    &format!("{left} {operator} {right}"),
                );
            }
        }
    }
}

#[test]
fn arithmetic_on_float_agrees_with_rust() {
    let operators: [(&str, FloatOperation); 4] = [
        ("+", |left, right| left + right),
        ("-", |left, right| left - right),
        ("*", |left, right| left * right),
        ("/", |left, right| left / right),
    ];
    for (operator, expected) in operators {
        let program = compiled(&format!(
            "float f(float left, float right) {{ return left {operator} right; }}"
        ));
        for left in EDGE_FLOATS {
            for right in EDGE_FLOATS {
                assert_same(
                    value_of(&program, &[Value::Float(left), Value::Float(right)]),
                    Some(Value::Float(expected(left, right))),
                    &format!("{left:?} {operator} {right:?}"),
                );
            }
        }
    }
    let negate = compiled("float f(float value) { return -value; }");
    for value in EDGE_FLOATS {
        assert_same(
            value_of(&negate, &[Value::Float(value)]),
            Some(Value::Float(-value)),
            &format!("-{value:?}"),
        );
    }
}

/// Compares all pairs of values with all six operators.
fn check_comparisons<Number: Copy + PartialOrd + std::fmt::Debug>(
    type_name: &str,
    numbers: &[Number],
    as_value: fn(Number) -> Value,
) {
    let operators: [(&str, Comparison<Number>); 6] = [
        ("==", |left, right| left == right),
        ("!=", |left, right| left != right),
        ("<", |left, right| left < right),
        ("<=", |left, right| left <= right),
        (">", |left, right| left > right),
        (">=", |left, right| left >= right),
    ];
    for (operator, expected) in operators {
        let program = compiled(&format!(
            "bool f({type_name} left, {type_name} right) {{ return left {operator} right; }}"
        ));
        for left in numbers {
            for right in numbers {
                assert_same(
                    value_of(&program, &[as_value(*left), as_value(*right)]),
                    Some(Value::Bool(expected(*left, *right))),
                    &format!("{left:?} {operator} {right:?}"),
                );
            }
        }
    }
}

#[test]
fn comparisons_agree_with_rust() {
    check_comparisons("int", &EDGE_INTEGERS, Value::Int);
    check_comparisons("byte", &EDGE_BYTES, Value::Byte);
    check_comparisons("float", &EDGE_FLOATS, Value::Float);
}

#[test]
fn conversions_agree_with_rust() {
    let check = |target: &str, source: Value, expected: Option<Value>| {
        let source_type = source.value_type();
        let program = compiled(&format!(
            "{target} f({source_type} value) {{ return {target}(value); }}"
        ));
        let text = format!("{target}({source:?})");
        assert_same(value_of(&program, &[source]), expected, &text);
    };
    for value in EDGE_INTEGERS {
        check("int", Value::Int(value), Some(Value::Int(value)));
        check(
            "byte",
            Value::Int(value),
            u8::try_from(value).ok().map(Value::Byte),
        );
        check("float", Value::Int(value), Some(Value::Float(value as f64)));
    }
    for value in EDGE_BYTES {
        check("int", Value::Byte(value), Some(Value::Int(value.into())));
        check("byte", Value::Byte(value), Some(Value::Byte(value)));
        check(
            "float",
            Value::Byte(value),
            Some(Value::Float(value.into())),
        );
    }
    for value in EDGE_FLOATS {
        // A cast to `i128` cuts towards zero and stays at the limits, far behind those of `i64`.
        let whole = (!value.is_nan()).then_some(value as i128);
        let as_int = whole.and_then(|whole| i64::try_from(whole).ok());
        let as_byte = whole.and_then(|whole| u8::try_from(whole).ok());
        check("int", Value::Float(value), as_int.map(Value::Int));
        check("byte", Value::Float(value), as_byte.map(Value::Byte));
        check("float", Value::Float(value), Some(Value::Float(value)));
    }
}

#[test]
fn a_failed_assertion_keeps_both_values() {
    let compared = |assertion: &str| {
        let program = compiled(&format!(
            "test \"t\" {{ byte small = 3; assert {assertion}; }}"
        ));
        let stop = run(&program, program.tests[0].function, &[], LIMIT).unwrap_err();
        match stop.reason {
            StopReason::AssertionFailed { compared } => {
                compared.map(|(left, right)| (left.to_string(), right.to_string()))
            }
            other => panic!("{other}"),
        }
    };
    let pair = |left: &str, right: &str| Some((left.to_string(), right.to_string()));

    assert_eq!(compared("1 + 2 == 4"), pair("3", "4"));
    assert_eq!(compared("small > 3"), pair("3", "3"));
    assert_eq!(compared("(0.5 != 1.0 / 2.0)"), pair("0.5", "0.5"));
    assert_eq!(compared("1.0e300 < 1.0"), pair("1.0e300", "1.0"));
    assert_eq!(compared("true == false"), pair("true", "false"));
    assert_eq!(compared("false"), None);
    assert_eq!(compared("!(1 == 1)"), None);
    assert_eq!(compared("1 == 2 && true"), None);
}

#[test]
fn a_stop_knows_the_calls_that_led_to_it() {
    let text = "int inner() { return 1 / 0; }
int outer() { return inner() + 1; }
test \"t\" { assert outer() == 1; }";
    let program = compiled(text);

    let stop = run(&program, program.tests[0].function, &[], LIMIT).unwrap_err();

    let calls: Vec<_> = stop
        .calls
        .iter()
        .map(|call| {
            let name = program.functions[call.function.0].name.as_str();
            (name, &text[call.range.start..call.range.end])
        })
        .collect();
    assert_eq!(calls, [("inner", "inner()"), ("outer", "outer()")]);
}

#[test]
fn calls_have_a_limit_of_depth() {
    let program = compiled("int f(int rest) { if (rest == 0) return 0; return f(rest - 1); }");
    let limit = i64::try_from(CALL_DEPTH_LIMIT).unwrap();
    let run_nested = |calls: i64| run(&program, FunctionIndex(0), &[Value::Int(calls)], 1_000_000);

    // The function that is run first is not called by the program.
    assert!(run_nested(limit).is_ok());
    let stop = run_nested(limit + 1).unwrap_err();
    assert!(matches!(stop.reason, StopReason::TooManyCalls));
    assert_eq!(stop.calls.len(), CALL_DEPTH_LIMIT);
}

#[test]
fn the_step_limit_is_exact() {
    let program = compiled("test \"t\" { mut int value = 1; value = 2; }");
    let function = program.tests[0].function;

    assert!(run(&program, function, &[], 3).is_ok());
    let stop = run(&program, function, &[], 2).unwrap_err();
    assert!(matches!(stop.reason, StopReason::StepLimit { limit: 2 }));
}
