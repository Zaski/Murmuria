//! OpenAI-compatible chat completions (OpenAI, Gemini, Grok, OpenRouter): one system and one user message, an
//! optional JSON schema for the answer. Text only: no tools, no files. The key goes in the Authorization header and
//! nowhere else: never in an error, a log or an answer.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::claude::{CallError, Reply};
use crate::providers::{self, ModelInfo, ProviderInfo};

/// One chat call.
pub struct Chat<'a> {
    pub provider: &'a ProviderInfo,
    pub model: &'a ModelInfo,
    /// The endpoint's base, such as `https://api.openai.com/v1`.
    pub base: &'a str,
    pub key: &'a str,
    pub system: &'a str,
    pub prompt: &'a str,
    pub schema: Option<&'a Value>,
    /// Empty when the provider does not take it.
    pub effort: &'a str,
    pub timeout: Duration,
}

/// The request body.
pub fn body(c: &Chat<'_>) -> Value {
    let mut b = json!({
        "model": c.model.id,
        "messages": [
            {"role": "system", "content": c.system},
            {"role": "user", "content": c.prompt},
        ],
    });
    if let Some(schema) = c.schema {
        b["response_format"] = json!({
            "type": "json_schema",
            "json_schema": {"name": "answer", "schema": schema, "strict": false},
        });
    }
    if !c.effort.is_empty() {
        b["reasoning_effort"] = json!(c.effort);
    }
    b
}

/// The first balanced `{…}` in a text, outside strings.
fn first_object(text: &str) -> Option<&str> {
    let start = text.find('{')?;
    let (mut depth, mut in_str, mut escaped) = (0usize, false, false);
    for (i, ch) in text[start..].char_indices() {
        if in_str {
            match ch {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match ch {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[start..start + i + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

/// An answer's text as structured output: the text as JSON, else its first object, else Null.
pub fn structured_of(text: &str) -> Value {
    serde_json::from_str::<Value>(text.trim())
        .ok()
        .filter(Value::is_object)
        .or_else(|| first_object(text).and_then(|o| serde_json::from_str(o).ok()))
        .unwrap_or(Value::Null)
}

/// A short excerpt of a provider's error answer, with the key taken out should it echo it.
fn excerpt(text: &str, key: &str) -> String {
    let clean = if key.is_empty() {
        text.to_owned()
    } else {
        text.replace(key, "…")
    };
    clean
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect()
}

/// The HTTP status of an answer as the error a caller acts on.
fn status_error(provider: &ProviderInfo, model: &str, status: u16, text: &str) -> CallError {
    match status {
        429 => CallError::Unavailable("busy".into()),
        500..=599 => CallError::Unavailable("unreachable".into()),
        401 | 403 => CallError::Failed(format!("{} refused the key", provider.name)),
        404 => CallError::Failed(format!("{} does not offer {model}", provider.name)),
        _ => CallError::Failed(format!("{} answered {status}: {text}", provider.name)),
    }
}

/// Make one chat call.
pub async fn chat(http: &reqwest::Client, c: Chat<'_>) -> Result<Reply, CallError> {
    let started = Instant::now();
    let url = format!("{}/chat/completions", c.base.trim_end_matches('/'));
    let answer = http
        .post(url)
        .bearer_auth(c.key)
        .timeout(c.timeout)
        .json(&body(&c))
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                CallError::Stalled(format!(
                    "{} did not answer in {} s",
                    c.provider.name,
                    c.timeout.as_secs()
                ))
            } else {
                CallError::Unavailable("unreachable".into())
            }
        })?;
    let status = answer.status().as_u16();
    let text = answer.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(status_error(
            c.provider,
            c.model.id,
            status,
            &excerpt(&text, c.key),
        ));
    }
    let data: Value = serde_json::from_str(&text).map_err(|_| {
        CallError::Failed(format!(
            "{} gave an answer that is not JSON",
            c.provider.name
        ))
    })?;
    let content = data["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    // Both ways these endpoints say they stopped an answer themselves.
    let choice = &data["choices"][0];
    let refused =
        choice["finish_reason"] == "content_filter" || choice["message"]["refusal"].is_string();
    let u = &data["usage"];
    let n = |v: &Value| v.as_i64().unwrap_or(0);
    let cached = n(&u["prompt_tokens_details"]["cached_tokens"]);
    let tokens_in = n(&u["prompt_tokens"]);
    let tokens_out = n(&u["completion_tokens"]);
    let cost_usd = u["cost"]
        .as_f64()
        .unwrap_or_else(|| providers::metered_cost(c.model, tokens_in, tokens_out));
    Ok(Reply {
        structured: structured_of(&content),
        result: content,
        stop: if refused {
            crate::detect::STOP_REFUSAL.into()
        } else {
            String::new()
        },
        session_id: None,
        model: c.model.id.to_owned(),
        effort: c.effort.to_owned(),
        tokens_in: (tokens_in - cached).max(0),
        tokens_out,
        tokens_cache: cached,
        cost_usd,
        duration_ms: started.elapsed().as_millis() as i64,
        tools: Vec::new(),
        rate: Vec::new(),
        context: Default::default(),
        paid_usd: cost_usd,
    })
}

/// The model ids an endpoint offers (GET `{base}/models`). Gemini's `models/` prefix is taken off.
pub async fn models(
    http: &reqwest::Client,
    provider: &ProviderInfo,
    base: &str,
    key: &str,
) -> Result<Vec<String>, CallError> {
    let r = http
        .get(format!("{}/models", base.trim_end_matches('/')))
        .bearer_auth(key)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .map_err(|_| CallError::Unavailable("unreachable".into()))?;
    let status = r.status().as_u16();
    let text = r.text().await.unwrap_or_default();
    if !(200..300).contains(&status) {
        return Err(status_error(
            provider,
            "models",
            status,
            &excerpt(&text, key),
        ));
    }
    let data: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    Ok(data["data"]
        .as_array()
        .or_else(|| data["models"].as_array())
        .map(|a| {
            a.iter()
                .filter_map(|m| m["id"].as_str().or_else(|| m["name"].as_str()))
                .map(|id| id.strip_prefix("models/").unwrap_or(id).to_owned())
                .collect()
        })
        .unwrap_or_default())
}

#[cfg(test)]
pub(crate) mod testing {
    use std::sync::{Arc, Mutex};

    use axum::Json;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{get, post};
    use serde_json::{Value, json};

    /// What a mock endpoint saw: each request's Authorization header and body.
    pub(crate) type Seen = Arc<Mutex<Vec<(String, Value)>>>;

    /// A mock OpenAI-compatible endpoint answering every chat with `status` and `answer`, and listing `offered`.
    pub(crate) async fn serve(status: u16, answer: Value, offered: Vec<&str>) -> (String, Seen) {
        let seen = Seen::default();
        let s = seen.clone();
        let s2 = seen.clone();
        let list = json!({"data": offered.iter().map(|id| json!({"id": id})).collect::<Vec<_>>()});
        let app = axum::Router::new()
            .route(
                "/v1/chat/completions",
                post(move |h: HeaderMap, Json(body): Json<Value>| {
                    let (s, answer) = (s.clone(), answer.clone());
                    async move {
                        let auth = h
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or_default()
                            .to_owned();
                        s.lock().unwrap().push((auth, body));
                        (StatusCode::from_u16(status).unwrap(), Json(answer))
                    }
                }),
            )
            .route(
                "/v1/models",
                get(move |h: HeaderMap| {
                    let (s, list) = (s2.clone(), list.clone());
                    async move {
                        let auth = h
                            .get("authorization")
                            .and_then(|v| v.to_str().ok())
                            .unwrap_or_default()
                            .to_owned();
                        s.lock().unwrap().push((auth, Value::Null));
                        if status == 200 {
                            (StatusCode::OK, Json(list))
                        } else {
                            (StatusCode::from_u16(status).unwrap(), Json(json!({})))
                        }
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (url, seen)
    }

    /// A chat answer with `content` and usage.
    pub(crate) fn answer(content: &str, extra_usage: Value) -> Value {
        let mut usage = json!({"prompt_tokens": 1000, "completion_tokens": 200,
            "prompt_tokens_details": {"cached_tokens": 100}});
        if let (Some(u), Value::Object(x)) = (usage.as_object_mut(), extra_usage) {
            u.extend(x);
        }
        json!({"choices": [{"message": {"role": "assistant", "content": content}}], "usage": usage})
    }
}

#[cfg(test)]
mod tests {
    use super::testing::*;
    use super::*;

    fn fake_key() -> String {
        ["sk-", "test-", &"Kq7".repeat(12)].concat()
    }

    fn call<'a>(
        base: &'a str,
        key: &'a str,
        schema: Option<&'a Value>,
        effort: &'a str,
    ) -> Chat<'a> {
        let (p, m) = providers::resolve("openai:gpt-5").unwrap();
        Chat {
            provider: p,
            model: m.unwrap(),
            base,
            key,
            system: "You write briefs.",
            prompt: "Task: add a button",
            schema,
            effort,
            timeout: Duration::from_secs(5),
        }
    }

    #[test]
    fn answers_become_structured_output_when_they_hold_an_object() {
        assert_eq!(structured_of(r#"{"brief":"b"}"#)["brief"], "b");
        assert_eq!(
            structured_of("Here it is:\n```json\n{\"brief\": \"a {b} \\\"c\\\"\"}\n```")["brief"],
            "a {b} \"c\""
        );
        assert_eq!(structured_of("no object"), Value::Null);
        assert_eq!(structured_of("[1, 2]"), Value::Null);
    }

    #[tokio::test]
    async fn a_chat_sends_both_messages_the_schema_and_the_key_and_reads_the_answer() {
        let (base, seen) = serve(200, answer(r#"{"brief": "Do it."}"#, json!({})), vec![]).await;
        let key = fake_key();
        let schema = json!({"type": "object", "properties": {"brief": {"type": "string"}}});
        let env = chat(
            &reqwest::Client::new(),
            call(&base, &key, Some(&schema), "high"),
        )
        .await
        .unwrap();
        assert_eq!(env.structured["brief"], "Do it.");
        assert_eq!(
            (env.tokens_in, env.tokens_out, env.tokens_cache),
            (900, 200, 100)
        );
        // 1000 prompt and 200 completion tokens at 1.25 and 10 USD per million.
        assert!((env.cost_usd - 0.00325).abs() < 1e-9, "{}", env.cost_usd);
        assert_eq!((env.model.as_str(), env.effort.as_str()), ("gpt-5", "high"));
        let (auth, sent) = seen.lock().unwrap()[0].clone();
        assert_eq!(auth, format!("Bearer {key}"));
        assert_eq!(sent["model"], "gpt-5");
        assert_eq!(
            sent["messages"][0],
            json!({"role": "system", "content": "You write briefs."})
        );
        assert_eq!(
            sent["messages"][1],
            json!({"role": "user", "content": "Task: add a button"})
        );
        assert_eq!(sent["response_format"]["type"], "json_schema");
        assert_eq!(sent["response_format"]["json_schema"]["schema"], schema);
        assert_eq!(sent["reasoning_effort"], "high");
        // Without a schema or an effort, neither is sent.
        let plain = body(&call(&base, &key, None, ""));
        assert!(plain.get("response_format").is_none() && plain.get("reasoning_effort").is_none());
    }

    #[tokio::test]
    async fn a_cost_the_provider_reports_wins_over_the_list_price() {
        let (base, _) = serve(200, answer("plain text", json!({"cost": 0.5})), vec![]).await;
        let key = fake_key();
        let env = chat(&reqwest::Client::new(), call(&base, &key, None, ""))
            .await
            .unwrap();
        assert_eq!(env.cost_usd, 0.5);
        assert_eq!(
            (env.result.as_str(), &env.structured),
            ("plain text", &Value::Null)
        );
    }

    #[tokio::test]
    async fn errors_say_what_happened_and_never_hold_the_key() {
        let key = fake_key();
        let echo = json!({"error": {"message": format!("bad key {key}")}});
        for (status, want) in [
            (429, CallError::Unavailable("busy".into())),
            (503, CallError::Unavailable("unreachable".into())),
            (401, CallError::Failed("OpenAI refused the key".into())),
            (403, CallError::Failed("OpenAI refused the key".into())),
            (404, CallError::Failed("OpenAI does not offer gpt-5".into())),
        ] {
            let (base, _) = serve(status, echo.clone(), vec![]).await;
            let got = chat(&reqwest::Client::new(), call(&base, &key, None, "")).await;
            assert_eq!(got, Err(want), "{status}");
        }
        let (base, _) = serve(400, echo.clone(), vec![]).await;
        let got = chat(&reqwest::Client::new(), call(&base, &key, None, ""))
            .await
            .unwrap_err();
        let text = got.text();
        assert!(
            text.starts_with("OpenAI answered 400") && !text.contains(&key),
            "{text}"
        );
        let closed = crate::ollama::testing::closed_port().await;
        let got = chat(&reqwest::Client::new(), call(&closed, &key, None, "")).await;
        assert_eq!(got, Err(CallError::Unavailable("unreachable".into())));
    }

    #[tokio::test]
    async fn the_models_list_drops_geminis_prefix() {
        let (base, seen) = serve(200, json!({}), vec!["models/gemini-2.5-pro", "gpt-5"]).await;
        let key = fake_key();
        let p = providers::provider("gemini").unwrap();
        let ids = models(&reqwest::Client::new(), p, &base, &key)
            .await
            .unwrap();
        assert_eq!(ids, vec!["gemini-2.5-pro".to_owned(), "gpt-5".to_owned()]);
        assert_eq!(seen.lock().unwrap()[0].0, format!("Bearer {key}"));
        let (base, _) = serve(401, json!({}), vec![]).await;
        assert_eq!(
            models(&reqwest::Client::new(), p, &base, &key).await,
            Err(CallError::Failed("Gemini refused the key".into()))
        );
    }
}
