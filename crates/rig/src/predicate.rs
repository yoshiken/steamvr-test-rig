//! Conditions on a JSON answer, for `wait`. No SteamVR here.
//!
//! `until` maps paths in the answer (`visible`, `scene.pid`, `regions.0`: object keys and
//! array indices joined by dots) to conditions. A condition is either a value the field must
//! equal, or an object of tests that must all hold:
//!
//! | test | holds when the field … |
//! |---|---|
//! | `eq` / `ne` | equals / does not equal the value |
//! | `gt` `gte` `lt` `lte` | is a number above / at least / below / at most it |
//! | `within: [target, tol]` | is a number (or array of numbers) each within `tol` of `target`'s |
//! | `beyond: [target, tol]` | is not `within` |
//! | `exists` | is (`true`) or is not (`false`) in the answer |
//! | `contains` | is an array with an element equal to the value |
//!
//! A missing field reads as `null`. An object counts as tests only when all its keys are
//! test names; any other object is a value to equal.

use serde_json::{Map, Value};

const TESTS: [&str; 10] = [
    "eq", "ne", "gt", "gte", "lt", "lte", "within", "beyond", "exists", "contains",
];

/// The field at `path` (dot-separated keys and indices), if there is one.
pub fn lookup<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    if path.is_empty() {
        return Some(value);
    }
    path.split('.').try_fold(value, |v, key| match v {
        Value::Object(m) => m.get(key),
        Value::Array(a) => key.parse::<usize>().ok().and_then(|i| a.get(i)),
        _ => None,
    })
}

/// Whether every condition in `until` holds for `answer`, or why a condition makes no sense.
pub fn check(answer: &Value, until: &Map<String, Value>) -> Result<bool, String> {
    for (path, condition) in until {
        let field = lookup(answer, path);
        if !holds(field, condition).map_err(|e| format!("{path}: {e}"))? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Checks the conditions without an answer: the errors [`check`] would give.
pub fn validate(until: &Map<String, Value>) -> Result<(), String> {
    check(&Value::Null, until).map(|_| ())
}

fn is_tests(condition: &Value) -> Option<&Map<String, Value>> {
    condition
        .as_object()
        .filter(|m| !m.is_empty() && m.keys().all(|k| TESTS.contains(&k.as_str())))
}

fn holds(field: Option<&Value>, condition: &Value) -> Result<bool, String> {
    let Some(tests) = is_tests(condition) else {
        return Ok(same(field.unwrap_or(&Value::Null), condition));
    };
    let value = field.unwrap_or(&Value::Null);
    let number = value.as_f64();
    let mut all = true;
    for (test, arg) in tests {
        let ok = match test.as_str() {
            "eq" => same(value, arg),
            "ne" => !same(value, arg),
            "gt" | "gte" | "lt" | "lte" => {
                let limit = arg
                    .as_f64()
                    .ok_or_else(|| format!("{test} takes a number"))?;
                number.is_some_and(|n| match test.as_str() {
                    "gt" => n > limit,
                    "gte" => n >= limit,
                    "lt" => n < limit,
                    _ => n <= limit,
                })
            }
            "within" => within(value, arg)?,
            "beyond" => !within(value, arg)?,
            "exists" => {
                let want = arg.as_bool().ok_or("exists takes true or false")?;
                field.is_some() == want
            }
            "contains" => value
                .as_array()
                .is_some_and(|a| a.iter().any(|v| same(v, arg))),
            other => return Err(format!("no test {other}")),
        };
        all &= ok;
    }
    Ok(all)
}

/// Equal, with numbers compared as numbers (`1` equals `1.0`).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

fn within(value: &Value, arg: &Value) -> Result<bool, String> {
    let bad = || "within and beyond take [target, tolerance]".to_string();
    let [target, tol] = arg.as_array().map(Vec::as_slice).ok_or_else(bad)? else {
        return Err(bad());
    };
    let tol = tol.as_f64().ok_or_else(bad)?;
    let numbers = |v: &Value| -> Option<Vec<f64>> {
        match v {
            Value::Number(n) => n.as_f64().map(|n| vec![n]),
            Value::Array(a) => a.iter().map(Value::as_f64).collect(),
            _ => None,
        }
    };
    let target = numbers(target).ok_or_else(bad)?;
    Ok(numbers(value).is_some_and(|v| {
        v.len() == target.len() && v.iter().zip(&target).all(|(v, t)| (v - t).abs() <= tol)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn until(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn paths_reach_into_objects_and_arrays() {
        let v = json!({ "scene": { "pid": 7 }, "regions": [[1, 2, 3], [4, 5, 6]] });
        assert_eq!(lookup(&v, "scene.pid"), Some(&json!(7)));
        assert_eq!(lookup(&v, "regions.1.2"), Some(&json!(6)));
        assert_eq!(lookup(&v, "regions.x"), None);
        assert_eq!(lookup(&v, "nope.deeper"), None);
        assert_eq!(lookup(&v, ""), Some(&v));
    }

    #[test]
    fn a_plain_value_must_be_equal() {
        let v = json!({ "visible": true, "alpha": 1, "image": { "width": 4 } });
        assert_eq!(check(&v, &until(json!({ "visible": true }))), Ok(true));
        assert_eq!(check(&v, &until(json!({ "visible": false }))), Ok(false));
        assert_eq!(check(&v, &until(json!({ "alpha": 1.0 }))), Ok(true));
        assert_eq!(
            check(&v, &until(json!({ "image": { "width": 4 } }))),
            Ok(true)
        );
        // A missing field is null.
        assert_eq!(check(&v, &until(json!({ "device": null }))), Ok(true));
        // Every condition must hold.
        assert_eq!(
            check(&v, &until(json!({ "visible": true, "alpha": 0 }))),
            Ok(false)
        );
    }

    #[test]
    fn numbers_compare() {
        let v = json!({ "alpha": 0.5, "name": "x" });
        let t = |c: Value| check(&v, &until(json!({ "alpha": c })));
        assert_eq!(t(json!({ "gt": 0.4 })), Ok(true));
        assert_eq!(t(json!({ "gt": 0.5 })), Ok(false));
        assert_eq!(t(json!({ "gte": 0.5, "lte": 0.5 })), Ok(true));
        assert_eq!(t(json!({ "lt": 0.5 })), Ok(false));
        assert_eq!(t(json!({ "ne": 1 })), Ok(true));
        assert_eq!(t(json!({ "eq": 0.5 })), Ok(true));
        // Not a number: no comparison holds.
        assert_eq!(check(&v, &until(json!({ "name": { "gt": 0 } }))), Ok(false));
        assert!(t(json!({ "gt": "a" })).is_err());
    }

    #[test]
    fn colors_are_near_or_far() {
        let v = json!({ "center": [200, 10, 12] });
        let t = |c: Value| check(&v, &until(json!({ "center": c })));
        assert_eq!(t(json!({ "within": [[200, 0, 0], 15] })), Ok(true));
        assert_eq!(t(json!({ "within": [[40, 40, 40], 15] })), Ok(false));
        assert_eq!(t(json!({ "beyond": [[40, 40, 40], 15] })), Ok(true));
        assert_eq!(t(json!({ "within": [[200, 0], 15] })), Ok(false));
        assert!(t(json!({ "within": [1] })).is_err());
    }

    #[test]
    fn presence_and_absence() {
        let v = json!({ "scene": { "pid": 5 } });
        let t = |p: &str, c: Value| check(&v, &until(json!({ p: c })));
        assert_eq!(t("scene.pid", json!({ "exists": true })), Ok(true));
        assert_eq!(t("app", json!({ "exists": false })), Ok(true));
        assert_eq!(t("scene.pid", json!({ "ne": null })), Ok(true));
        assert!(t("app", json!({ "exists": 1 })).is_err());
    }

    #[test]
    fn arrays_contain() {
        let v = json!({ "types": ["ButtonPress", "DashboardActivated"], "n": 3 });
        let t = |p: &str, c: Value| check(&v, &until(json!({ p: c })));
        assert_eq!(
            t("types", json!({ "contains": "DashboardActivated" })),
            Ok(true)
        );
        assert_eq!(t("types", json!({ "contains": "Quit" })), Ok(false));
        assert_eq!(t("n", json!({ "contains": 3 })), Ok(false));
    }

    #[test]
    fn bad_conditions_show_before_any_answer() {
        assert!(validate(&until(json!({ "a": { "gt": "x" } }))).is_err());
        assert!(validate(&until(json!({ "a": { "within": 3 } }))).is_err());
        assert!(validate(&until(json!({ "a": { "gt": 1 } }))).is_ok());
        // An object with other keys is a value to equal, not tests.
        assert!(validate(&until(json!({ "a": { "gt": 1, "x": 2 } }))).is_ok());
    }
}
