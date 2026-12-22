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
}
