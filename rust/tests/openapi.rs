//! `resources/js/api/openapi.json`, which the frontend's client is generated
//! from, is the OpenAPI 3.1 document this server generates (utoipa).

use serde_json::Value;

#[test]
fn committed_document_is_current() {
    let generated = serde_json::to_value(monica::api::openapi()).unwrap();
    assert_eq!(generated["openapi"], "3.1.0");
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../resources/js/api/openapi.json");
    let committed: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(committed == generated, "openapi.json is out of date: run `bun run api:generate`");
}
