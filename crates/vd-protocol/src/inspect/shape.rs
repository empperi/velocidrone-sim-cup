//! Pure recursive structural JSON shape fingerprinting.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

/// Computes a canonical, key-order-invariant structural shape signature for a [`Value`].
///
/// - `Null` becomes `"null"`
/// - `Bool` becomes `"bool"`
/// - `Number` becomes `"int"` (`is_i64() || is_u64()`) or `"float"`
/// - `String` becomes `"string"`
/// - `Array` becomes `"[]"` or `"[<shape1> | <shape2>]"` with deduplicated sorted element shapes
/// - `Object` becomes `"{}"` or `"{key1: <shape1>, key2: <shape2>}"` sorted lexicographically
pub fn fingerprint_json_shape(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(_) => "bool".to_owned(),
        Value::Number(num) => fingerprint_number_shape(num),
        Value::String(_) => "string".to_owned(),
        Value::Array(items) => fingerprint_array_shape(items),
        Value::Object(map) => fingerprint_object_shape(map),
    }
}

fn fingerprint_number_shape(num: &serde_json::Number) -> String {
    if num.is_i64() || num.is_u64() {
        "int".to_owned()
    } else {
        "float".to_owned()
    }
}

fn fingerprint_array_shape(items: &[Value]) -> String {
    if items.is_empty() {
        return "[]".to_owned();
    }
    let unique_shapes: BTreeSet<String> = items.iter().map(fingerprint_json_shape).collect();
    let joined = unique_shapes.into_iter().collect::<Vec<_>>().join(" | ");
    format!("[{joined}]")
}

fn fingerprint_object_shape(map: &serde_json::Map<String, Value>) -> String {
    if map.is_empty() {
        return "{}".to_owned();
    }
    let sorted_fields: BTreeMap<&str, String> = map
        .iter()
        .map(|(key, val)| (key.as_str(), fingerprint_json_shape(val)))
        .collect();
    let fields: Vec<String> = sorted_fields
        .into_iter()
        .map(|(key, shape)| format!("{key}: {shape}"))
        .collect();
    format!("{{{}}}", fields.join(", "))
}
