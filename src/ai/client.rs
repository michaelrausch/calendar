//! A small client for the Claude Messages API (there is no official Rust SDK,
//! so this speaks HTTP directly).

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use anyhow::Context;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::error::AppError;

const MESSAGES: &str = "https://api.anthropic.com/v1/messages";
const API_VERSION: &str = "2026-10-21";
/// Lets the API re-run a declined request on a fallback model (`fallbacks: "default"`).
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

pub struct Claude {
    http: reqwest::Client,
    api_key: String,
    model: String,
    totals: Totals,
}

/// The parts of a Messages API response this app reads.
#[derive(Debug, Deserialize)]
pub struct Message {
    pub content: Vec<Value>,
    pub stop_reason: Option<String>,
    #[serde(default)]
    usage: Usage,
}

/// Tokens one call used (thinking counts as output).
#[derive(Debug, Default, Deserialize)]
struct Usage {
    #[serde(default)]
    input_tokens: u64,
    #[serde(default)]
    output_tokens: u64,
    #[serde(default)]
    cache_read_input_tokens: Option<u64>,
    #[serde(default)]
    cache_creation_input_tokens: Option<u64>,
}

/// Tokens used since the server started.
#[derive(Default)]
struct Totals {
    calls: AtomicU64,
    input: AtomicU64,
    output: AtomicU64,
}

impl Message {
    /// All text blocks, joined.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("")
            .trim()
            .to_owned()
    }

    pub fn refused(&self) -> bool {
        self.stop_reason.as_deref() == Some("refusal")
    }

    /// `(id, name, input)` of each tool call, in order.
    pub fn tool_uses(&self) -> Vec<(String, String, Value)> {
        self.content
            .iter()
            .filter(|b| b["type"] == "tool_use")
            .map(|b| {
                (
                    b["id"].as_str().unwrap_or_default().to_owned(),
                    b["name"].as_str().unwrap_or_default().to_owned(),
                    b["input"].clone(),
                )
            })
            .collect()
    }

    /// Fail unless the answer finished normally.
    fn complete(self) -> Result<Self, AppError> {
        match self.stop_reason.as_deref() {
            Some("refusal") => Err(AppError::Upstream("Claude declined this request".into())),
            Some("max_tokens") => Err(AppError::Upstream("Claude's answer was cut off".into())),
            _ => Ok(self),
        }
    }
}

impl Claude {
    pub fn new(api_key: String, model: String) -> anyhow::Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder()
                // Long enough for a thinking model working through several tool calls' worth of data.
                .timeout(Duration::from_secs(180))
                .build()
                .context("creating HTTP client")?,
            api_key,
            model,
            totals: Totals::default(),
        })
    }

    /// One log line per call: what it was for, its tokens, and the running total.
    fn log_usage(&self, what: &str, u: &Usage) {
        let input = u.input_tokens
            + u.cache_read_input_tokens.unwrap_or(0)
            + u.cache_creation_input_tokens.unwrap_or(0);
        let calls = self.totals.calls.fetch_add(1, Ordering::Relaxed) + 1;
        let total_in = self.totals.input.fetch_add(input, Ordering::Relaxed) + input;
        let total_out = self.totals.output.fetch_add(u.output_tokens, Ordering::Relaxed) + u.output_tokens;
        tracing::info!(
            feature = what,
            model = %self.model,
            input_tokens = input,
            output_tokens = u.output_tokens,
            cache_read = u.cache_read_input_tokens.unwrap_or(0),
            cache_write = u.cache_creation_input_tokens.unwrap_or(0),
            total_calls = calls,
            total_input_tokens = total_in,
            total_output_tokens = total_out,
            "Claude API tokens"
        );
    }

    /// Server-side fallback is offered for Opus, Sonnet and Fable, not Haiku.
    fn uses_fallbacks(&self) -> bool {
        !self.model.contains("haiku")
    }

    /// Send one Messages request; `model` (and `fallbacks`) are filled in here.
    /// `what` names the feature in the token log.
    pub async fn send(&self, what: &str, mut body: Value) -> Result<Message, AppError> {
        body["model"] = json!(self.model);
        let mut req = self
            .http
            .post(MESSAGES)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", API_VERSION);
        if self.uses_fallbacks() {
            body["fallbacks"] = json!("default");
            req = req.header("anthropic-beta", FALLBACK_BETA);
        }

        let res = req.json(&body).send().await.map_err(|e| {
            tracing::error!(error = ?e, "could not reach the Claude API");
            AppError::Upstream("Claude couldn't be reached".into())
        })?;
        let status = res.status();
        if !status.is_success() {
            let text = res.text().await.unwrap_or_default();
            tracing::error!(%status, body = %text, "Claude API error");
            let message = match status.as_u16() {
                401 | 403 => "the Claude API key was rejected (check [ai] in the config)",
                429 => "Claude is rate-limiting requests; try again in a minute",
                500..=599 => "Claude is unavailable right now; try again shortly",
                _ => "the Claude API rejected the request",
            };
            return Err(AppError::Upstream(message.into()));
        }
        let msg = res.json::<Message>().await.map_err(|e| {
            tracing::error!(error = ?e, "unreadable Claude API response");
            AppError::Upstream("Claude's answer couldn't be read".into())
        })?;
        self.log_usage(what, &msg.usage);
        Ok(msg)
    }

    /// One question whose answer is JSON matching `schema` (structured outputs).
    pub async fn json<T: DeserializeOwned>(
        &self,
        what: &str,
        system: &str,
        user: String,
        schema: Value,
        effort: &str,
    ) -> Result<T, AppError> {
        let msg = self
            .send(what, json!({
                "max_tokens": 16000,
                "system": system,
                "messages": [{ "role": "user", "content": user }],
                "output_config": {
                    "effort": effort,
                    "format": { "type": "json_schema", "schema": schema },
                },
            }))
            .await?
            .complete()?;
        serde_json::from_str(&msg.text()).map_err(|e| {
            tracing::error!(error = %e, text = %msg.text(), "Claude's JSON didn't match the schema");
            AppError::Upstream("Claude's answer couldn't be read".into())
        })
    }

    /// One question with a plain-text answer.
    pub async fn text(
        &self,
        what: &str,
        system: &str,
        user: String,
        effort: &str,
    ) -> Result<String, AppError> {
        let msg = self
            .send(what, json!({
                "max_tokens": 16000,
                "system": system,
                "messages": [{ "role": "user", "content": user }],
                "output_config": { "effort": effort },
            }))
            .await?
            .complete()?;
        Ok(msg.text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_text_and_tool_calls() {
        let m: Message = serde_json::from_value(json!({
            "content": [
                { "type": "thinking", "thinking": "" },
                { "type": "text", "text": "Let me look. " },
                { "type": "tool_use", "id": "t1", "name": "list_events", "input": { "start": "2026-12-01" } }
            ],
            "stop_reason": "tool_use"
        }))
        .unwrap();
        assert_eq!(m.text(), "Let me look.");
        let calls = m.tool_uses();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].1, "list_events");
        assert_eq!(calls[0].2["start"], "2026-12-01");
        assert!(!m.refused());
    }
}
