//! Types of the Murmuria HTTP/WS API, the one source of the interface's TypeScript types (record 0004, W3).
//!
//! The UI's TypeScript types are generated from this crate, and CI checks they match (record 0002, V4).
//! Only the shared shapes live here for now; the rest arrive with the core (rewrite step 4).

use serde::{Deserialize, Serialize};

/// The typed error every endpoint returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    /// Human-readable message, in the user's language.
    pub error: String,
    /// Stable machine code: `not_found`, `unknown_param`, `invalid_json`, `invalid_param`, `locked`, `internal`...
    pub code: String,
    /// The field the error is about, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

/// `{"ok": true}`, the answer of most actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ok {
    pub ok: bool,
}

/// `{"id": 3}`, the answer of a create.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Id {
    pub id: i64,
}

/// `POST /api/tasks/{id}/reject`: the task is built again, and the builder is told the owner's comment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RejectTask {
    /// Required: a missing or blank comment is refused with the field `comment`.
    #[serde(default)]
    pub comment: String,
}

/// `POST /api/tasks/{id}/retry`: the task runs again, from the next round or, with the flag, from round 0.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetryTask {
    #[serde(default)]
    pub from_round_zero: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_without_field_has_no_field_key() {
        let e = ApiError {
            error: "No existe".into(),
            code: "not_found".into(),
            field: None,
        };
        assert_eq!(
            serde_json::to_string(&e).unwrap(),
            r#"{"error":"No existe","code":"not_found"}"#
        );
    }

    #[test]
    fn error_round_trips_with_field() {
        let json = r#"{"error":"Debe ser >= 0","code":"invalid_param","field":"budget_usd"}"#;
        let e: ApiError = serde_json::from_str(json).unwrap();
        assert_eq!(e.field.as_deref(), Some("budget_usd"));
        assert_eq!(serde_json::to_string(&e).unwrap(), json);
    }

    #[test]
    fn retry_defaults_to_the_next_round() {
        let r: RetryTask = serde_json::from_str("{}").unwrap();
        assert!(!r.from_round_zero);
        let r: RetryTask = serde_json::from_str(r#"{"from_round_zero":true}"#).unwrap();
        assert!(r.from_round_zero);
    }
}
