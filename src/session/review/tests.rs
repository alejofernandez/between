//! US-073: SR-45, TR-03. The form of a request, with each limit at its value and
//! one above.
use super::*;
use serde_json::{Value, json};

fn comment() -> Value {
    json!({"fileId": "f1", "side": "new", "first": 1, "last": 1, "text": "x"})
}

fn request(comments: Vec<Value>, general: Value) -> Value {
    json!({"v": VERSION, "resource": "r", "generation": 1, "comments": comments, "general": general})
}

fn accepted(value: &Value) -> bool {
    parse(value.to_string().as_bytes()).is_some()
}

#[test]
fn a_request_is_read_completely_and_in_file_order() {
    let mut second = comment();
    second["fileId"] = json!("f2");
    let mut old = comment();
    old["side"] = json!("old");
    old["last"] = json!(3);
    let review = parse(
        request(vec![second, old, comment()], json!("y"))
            .to_string()
            .as_bytes(),
    );
    let review = review.unwrap();
    let order: Vec<_> = review
        .comments
        .iter()
        .map(|c| (c.file, c.last, c.side))
        .collect();
    let (old, new) = (report::Side::Old, report::Side::New);
    assert_eq!(order, [(0, 1, new), (0, 3, old), (1, 1, new)]);
    assert_eq!(review.general.as_deref(), Some("y"));
    assert!(
        accepted(&request(vec![], Value::Null)),
        "a review without comments"
    );
}

#[test]
fn every_limit_holds_at_its_value() {
    let with = |key: &str, value: Value| {
        let mut comment = comment();
        comment[key] = value;
        request(vec![comment], Value::Null)
    };
    let range = |first: usize, last: usize| {
        let mut comment = comment();
        comment["first"] = json!(first);
        comment["last"] = json!(last);
        request(vec![comment], Value::Null)
    };
    for (value, good) in [
        (with("text", json!("a".repeat(MAX_TEXT))), true),
        (with("text", json!("a".repeat(MAX_TEXT + 1))), false),
        // Bytes, not characters.
        (with("text", json!("é".repeat(MAX_TEXT / 2))), true),
        (with("text", json!("é".repeat(MAX_TEXT / 2 + 1))), false),
        (request(vec![], json!("a".repeat(MAX_TEXT))), true),
        (request(vec![], json!("a".repeat(MAX_TEXT + 1))), false),
        (request(vec![comment(); MAX_COMMENTS], Value::Null), true),
        (
            request(vec![comment(); MAX_COMMENTS + 1], Value::Null),
            false,
        ),
        (range(5, 4 + MAX_RANGE), true),
        (range(5, 5 + MAX_RANGE), false),
        (range(MAX_LINES, MAX_LINES), true),
        (range(MAX_LINES, MAX_LINES + 1), false),
        (range(MAX_LINES + 1, MAX_LINES + 1), false),
    ] {
        assert_eq!(accepted(&value), good, "{:.200}", value.to_string());
    }
    let mut body = request(vec![], Value::Null).to_string();
    body.push_str(&" ".repeat(MAX_BODY - body.len()));
    assert!(parse(body.as_bytes()).is_some());
    body.push(' ');
    assert!(parse(body.as_bytes()).is_none());
}

#[test]
fn a_malformed_request_is_refused_as_a_whole() {
    let change = |key: &str, value: Value| {
        let mut request = request(vec![comment()], Value::Null);
        request[key] = value;
        request
    };
    for (key, value) in [
        ("v", json!(VERSION - 1)),
        ("v", json!("11")),
        ("generation", json!(0)),
        ("generation", json!(2_147_483_648_u64)),
        ("general", json!("")),
        ("general", json!(" \n\t")),
        ("general", json!(1)),
        ("comments", Value::Null),
        ("comments", json!({})),
        ("comments", json!([["f1", "new", 1, 1, "x"]])),
        ("path", json!("src/main.rs")),
        ("ticket", json!("x")),
    ] {
        assert!(!accepted(&change(key, value.clone())), "{key}: {value}");
    }
    for (key, value) in [
        ("fileId", json!("1")),
        ("fileId", json!("f0")),
        ("fileId", json!("f2001")),
        ("side", json!("both")),
        ("side", json!("New")),
        ("first", json!(0)),
        ("first", json!(2)),
        ("first", json!(-1)),
        ("first", json!(1.0)),
        ("last", json!(0)),
        ("text", json!("")),
        ("text", json!(" \n")),
        ("text", Value::Null),
        ("path", json!("src/main.rs")),
        ("code", json!("x")),
        ("version", json!("x")),
    ] {
        let mut wrong = comment();
        wrong[key] = value.clone();
        assert!(
            !accepted(&request(vec![comment(), wrong], Value::Null)),
            "{key}: {value}"
        );
    }
    for key in ["v", "resource", "generation", "comments", "general"] {
        let mut request = request(vec![], Value::Null);
        request.as_object_mut().unwrap().remove(key);
        assert!(!accepted(&request), "without {key}");
    }
    let good = request(vec![], Value::Null).to_string();
    for body in [
        String::new(),
        "null".to_owned(),
        format!("[{good}]"),
        format!("{good}{good}"),
        r#"[11,"r",1,[],null]"#.to_owned(),
        good.replace("\"v\":", "\"v\":11,\"v\":"),
    ] {
        assert!(parse(body.as_bytes()).is_none(), "{body}");
    }
    assert!(parse(b"\xff").is_none());
}

#[test]
fn the_example_and_the_limits_of_the_api_document_are_the_real_ones() {
    let document = include_str!("../../../docs/API.md");
    let block = |label: &str| {
        let (_, rest) = document
            .split_once(&format!("\n```json {label}\n"))
            .unwrap();
        rest.split_once("\n```").unwrap().0
    };
    let review = parse(block("review").as_bytes()).expect("a valid example");
    assert_eq!(review.comments.len(), 1);
    let limits: serde_json::Value = serde_json::from_str(block("limits")).unwrap();
    for (name, value) in [
        ("reviewBytes", MAX_BODY),
        ("comments", MAX_COMMENTS),
        ("commentBytes", MAX_TEXT),
        ("commentLines", MAX_RANGE),
    ] {
        assert_eq!(limits[name], value, "{name}");
    }
}
