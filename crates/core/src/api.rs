//! The HTTP API. Every error is an [`ApiError`] with a stable code; the
//! interface words it in the user's language. So far: health, projects and usage caps.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use murmuria_api_types::ApiError;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::caps;
use crate::db::{CapStore, NewCap, NewProject, Project, ProjectStore, Window, now_ms};

#[derive(Clone)]
pub struct AppState<S> {
    pub store: S,
}

pub fn router<S: ProjectStore + CapStore>(state: AppState<S>) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route(
            "/api/projects",
            get(list_projects::<S>).post(create_project::<S>),
        )
        .route("/api/projects/{id}", get(get_project::<S>))
        .route("/api/projects/{id}/caps", get(project_caps::<S>))
        .route("/api/caps", post(add_cap::<S>))
        .route("/api/usage-events", post(usage_event::<S>))
        .with_state(state)
}

pub struct Failure(StatusCode, ApiError);

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}

fn fail(status: StatusCode, code: &str, error: &str, field: Option<&str>) -> Failure {
    Failure(
        status,
        ApiError {
            error: error.into(),
            code: code.into(),
            field: field.map(str::to_owned),
        },
    )
}

fn not_found() -> Failure {
    fail(StatusCode::NOT_FOUND, "not_found", "No such project", None)
}

fn database(e: sqlx::Error) -> Failure {
    if let sqlx::Error::Database(d) = &e {
        if d.is_unique_violation() {
            return fail(
                StatusCode::CONFLICT,
                "conflict",
                "That name is already taken",
                Some("name"),
            );
        }
        if d.is_check_violation() || d.is_foreign_key_violation() {
            return fail(
                StatusCode::UNPROCESSABLE_ENTITY,
                "invalid",
                "A value is not valid",
                None,
            );
        }
    }
    eprintln!("murmuria-core: {e}");
    fail(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "Internal error",
        None,
    )
}

async fn health() -> Json<Value> {
    Json(json!({"ok": true, "version": env!("CARGO_PKG_VERSION")}))
}

async fn list_projects<S: ProjectStore>(
    State(st): State<AppState<S>>,
) -> Result<Json<Vec<Project>>, Failure> {
    st.store.projects().await.map(Json).map_err(database)
}

async fn create_project<S: ProjectStore>(
    State(st): State<AppState<S>>,
    Json(new): Json<NewProject>,
) -> Result<(StatusCode, Json<Project>), Failure> {
    if new.name.trim().is_empty() {
        return Err(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            "A project needs a name",
            Some("name"),
        ));
    }
    let p = st.store.create_project(new).await.map_err(database)?;
    Ok((StatusCode::CREATED, Json(p)))
}

async fn get_project<S: ProjectStore>(
    State(st): State<AppState<S>>,
    Path(id): Path<i64>,
) -> Result<Json<Project>, Failure> {
    st.store
        .project(id)
        .await
        .map_err(database)?
        .map(Json)
        .ok_or_else(not_found)
}

/// The caps that apply to a project now, per usage window, with where each comes from.
async fn project_caps<S: ProjectStore + CapStore>(
    State(st): State<AppState<S>>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, Failure> {
    st.store
        .project(id)
        .await
        .map_err(database)?
        .ok_or_else(not_found)?;
    let events = st.store.usage_events().await.map_err(database)?;
    let now = now_ms();
    let mut out = serde_json::Map::new();
    for window in [Window::Weekly, Window::FiveHour] {
        let rules = st.store.caps(window).await.map_err(database)?;
        let cap = caps::effective(&rules, &events, id, now);
        out.insert(
            window.as_str().to_owned(),
            serde_json::to_value(cap).unwrap_or(Value::Null),
        );
    }
    Ok(Json(Value::Object(out)))
}

/// Add a cap rule. Temporary ones carry an end date, an end event, or both.
async fn add_cap<S: CapStore>(
    State(st): State<AppState<S>>,
    Json(cap): Json<NewCap>,
) -> Result<(StatusCode, Json<Value>), Failure> {
    if !(0.0..=100.0).contains(&cap.pct) {
        return Err(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            "A cap is a percentage from 0 to 100",
            Some("pct"),
        ));
    }
    let id = st.store.add_cap(cap).await.map_err(database)?;
    Ok((StatusCode::CREATED, Json(json!({"id": id}))))
}

#[derive(Deserialize)]
struct NewUsageEvent {
    name: String,
}

/// Record that something happened to the account now (such as `reset_used`); caps that end on it stop.
async fn usage_event<S: CapStore>(
    State(st): State<AppState<S>>,
    Json(e): Json<NewUsageEvent>,
) -> Result<StatusCode, Failure> {
    let name = e.name.trim();
    if name.is_empty() {
        return Err(fail(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid",
            "The event needs a name",
            Some("name"),
        ));
    }
    st.store
        .record_usage_event(name, now_ms())
        .await
        .map_err(database)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::tests::store;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn call(
        app: &Router,
        method: &str,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("content-type", "application/json");
        let req = req
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .expect("request");
        let res = app.clone().oneshot(req).await.expect("response");
        let status = res.status();
        let bytes = res.into_body().collect().await.expect("body").to_bytes();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    #[tokio::test]
    async fn projects_round_trip_with_typed_errors() {
        let (db, dir) = store("api-projects").await;
        let app = router(AppState { store: db });
        assert_eq!(call(&app, "GET", "/api/health", None).await.1["ok"], true);
        let (status, p) = call(
            &app,
            "POST",
            "/api/projects",
            Some(json!({"name": "Murmuria"})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let (status, dup) = call(
            &app,
            "POST",
            "/api/projects",
            Some(json!({"name": "Murmuria"})),
        )
        .await;
        assert_eq!(
            (status, dup["code"].clone(), dup["field"].clone()),
            (StatusCode::CONFLICT, json!("conflict"), json!("name"))
        );
        let (status, empty) = call(&app, "POST", "/api/projects", Some(json!({"name": " "}))).await;
        assert_eq!(
            (status, empty["code"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid"))
        );
        let (_, list) = call(&app, "GET", "/api/projects", None).await;
        assert_eq!(list.as_array().map(Vec::len), Some(1));
        let (status, got) = call(&app, "GET", &format!("/api/projects/{}", p["id"]), None).await;
        assert_eq!(
            (status, got["name"].clone()),
            (StatusCode::OK, json!("Murmuria"))
        );
        let (status, missing) = call(&app, "GET", "/api/projects/999", None).await;
        assert_eq!(
            (status, missing["code"].clone()),
            (StatusCode::NOT_FOUND, json!("not_found"))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn layered_caps_through_the_api() {
        let (db, dir) = store("api-caps").await;
        let app = router(AppState { store: db });
        let (_, m) = call(
            &app,
            "POST",
            "/api/projects",
            Some(json!({"name": "Murmuria"})),
        )
        .await;
        let (_, o) = call(
            &app,
            "POST",
            "/api/projects",
            Some(json!({"name": "Other"})),
        )
        .await;
        let (_, before) = call(
            &app,
            "GET",
            &format!("/api/projects/{}/caps", o["id"]),
            None,
        )
        .await;
        assert_eq!(before["weekly"]["pct"], 100.0);
        assert_eq!(before["weekly"]["source"]["kind"], "product_default");
        for cap in [
            json!({"pct": 60}),
            json!({"project_id": m["id"], "pct": 75, "may_exceed_global": true}),
            json!({"project_id": m["id"], "pct": 100, "may_exceed_global": true,
                   "ends_at": now_ms() + 3_600_000, "ends_on_event": "reset_used"}),
        ] {
            assert_eq!(
                call(&app, "POST", "/api/caps", Some(cap)).await.0,
                StatusCode::CREATED
            );
        }
        assert_eq!(
            call(&app, "POST", "/api/caps", Some(json!({"pct": 101})))
                .await
                .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let (_, mine) = call(
            &app,
            "GET",
            &format!("/api/projects/{}/caps", m["id"]),
            None,
        )
        .await;
        assert_eq!(
            (
                mine["weekly"]["pct"].clone(),
                mine["weekly"]["source"]["kind"].clone()
            ),
            (json!(100.0), json!("temporary"))
        );
        assert_eq!(mine["weekly"]["above_global"], true);
        assert_eq!(mine["five_hour"]["source"]["kind"], "product_default");
        let (_, other) = call(
            &app,
            "GET",
            &format!("/api/projects/{}/caps", o["id"]),
            None,
        )
        .await;
        assert_eq!(other["weekly"]["pct"], 60.0);
        assert_eq!(
            call(
                &app,
                "POST",
                "/api/usage-events",
                Some(json!({"name": "reset_used"}))
            )
            .await
            .0,
            StatusCode::NO_CONTENT
        );
        let (_, after) = call(
            &app,
            "GET",
            &format!("/api/projects/{}/caps", m["id"]),
            None,
        )
        .await;
        assert_eq!(
            (
                after["weekly"]["pct"].clone(),
                after["weekly"]["source"]["kind"].clone()
            ),
            (json!(75.0), json!("project"))
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
