use nerez::json::Json;

#[test]
fn values_are_written_without_spaces() {
    let value = Json::Object(vec![
        ("version", Json::Number(1)),
        ("succeeded", Json::Boolean(false)),
        ("command", Json::Null),
        (
            "tests",
            Json::Array(vec![Json::text("a"), Json::Object(vec![])]),
        ),
    ]);

    assert_eq!(
        value.to_string(),
        r#"{"version":1,"succeeded":false,"command":null,"tests":["a",{}]}"#
    );
}

#[test]
fn text_is_escaped() {
    assert_eq!(
        Json::text("\"\\\n\r\t\u{1}\u{7f} žluť").to_string(),
        "\"\\\"\\\\\\n\\r\\t\\u0001\u{7f} žluť\""
    );
}
