//! A Signal bot for the assistant, through signal-cli-rest-api in `json-rpc`
//! mode: messages arrive over one websocket (`/v1/receive/{number}`) as they
//! come, and replies go out with `POST /v2/send`.
//!
//! The API is linked to the user's own number, so the bot lives in Note to
//! Self: it answers only messages the user sends there from their own devices,
//! and replies there. Messages from anyone else, and group messages, are
//! ignored.
//!
//! Like the web chat, the assistant only proposes changes. The bot lists them,
//! numbered, under its reply, and applies those the user confirms ("yes",
//! "1 3") with the item's ETag; any other message counts as not applying them.
//!
//! Unasked, it also sends a good-morning and a good-night message and reminds
//! the user of events shortly before they start ([`schedule`]).

mod schedule;

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use anyhow::{Context, bail};
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest, http::HeaderValue};
use url::Url;

use crate::{
    ai::{Action, Channel},
    caldav,
    config::SignalConfig,
    error::AppError,
    state::{AppState, UserState},
};

/// How often to ping over the websocket, so proxies don't close it as idle.
const PING_EVERY: Duration = Duration::from_secs(30);
const FIRST_BACKOFF: Duration = Duration::from_secs(5);
const MAX_BACKOFF: Duration = Duration::from_secs(5 * 60);
/// Timestamps of the bot's own messages kept, so it never answers itself.
const REMEMBER_SENT: usize = 50;
/// A message after this long a pause starts a new conversation.
const IDLE: Duration = Duration::from_secs(30 * 60);
/// Messages that start a new conversation.
const NEW: &[&str] = &["new", "/new", "reset", "/reset", "start over"];

/// Run the bot until the server stops.
pub async fn run(state: AppState, config: SignalConfig) {
    let plan = schedule::Plan {
        morning: config.morning,
        night: config.night,
        remind_minutes: config.remind_minutes,
    };
    let mut bot = match Bot::new(config) {
        Ok(b) => b,
        Err(e) => {
            tracing::error!(error = format!("{e:#}"), "Signal bot not started");
            return;
        }
    };
    tokio::spawn(schedule::run(state.clone(), bot.outbox.clone(), plan));
    let mut backoff = FIRST_BACKOFF;
    loop {
        let result = bot.listen(&state, &mut backoff).await;
        match result {
            Ok(()) => tracing::warn!(retry_in = ?backoff, "Signal connection closed"),
            Err(e) => tracing::warn!(error = format!("{e:#}"), retry_in = ?backoff, "Signal connection failed"),
        }
        tokio::time::sleep(backoff).await;
        backoff = (backoff * 2).min(MAX_BACKOFF);
    }
}

/// Sends to Note to Self, and remembers what it sent so the bot doesn't answer
/// it. Shared by the bot's replies and the scheduled messages.
#[derive(Clone)]
struct Outbox {
    http: reqwest::Client,
    send_url: Url,
    number: String,
    sent: Arc<Mutex<VecDeque<u64>>>,
}

impl Outbox {
    async fn send(&self, text: &str) -> anyhow::Result<()> {
        let body = json!({ "message": text, "number": self.number, "recipients": [self.number] });
        let res = checked(self.http.post(self.send_url.clone()).json(&body).send().await?).await?;
        let sent: Value = res.json().await.unwrap_or_default();
        if let Some(t) = sent_timestamp(&sent) {
            let mut all = self.sent.lock().unwrap_or_else(PoisonError::into_inner);
            if all.len() >= REMEMBER_SENT {
                all.pop_front();
            }
            all.push_back(t);
        }
        Ok(())
    }

    fn sent_by_us(&self, timestamp: u64) -> bool {
        self.sent.lock().unwrap_or_else(PoisonError::into_inner).contains(&timestamp)
    }
}

struct Bot {
    outbox: Outbox,
    receive_url: Url,
    api_key: Option<HeaderValue>,
    number: String,
    /// The assistant conversation, while it lasts, and when it last heard from the user.
    conversation: Option<String>,
    last_message: Option<Instant>,
    /// Proposals waiting for the user's answer, in the order they were listed.
    pending: Vec<Action>,
    /// Ids of proposals applied or not applied since the assistant last heard, to tell it.
    applied: Vec<String>,
    skipped: Vec<String>,
}

impl Bot {
    fn new(config: SignalConfig) -> anyhow::Result<Self> {
        let mut receive_url = config.url.join("v1/receive/").context("signal.url")?;
        receive_url
            .path_segments_mut()
            .map_err(|()| anyhow::anyhow!("signal.url can't be a base URL"))?
            .pop_if_empty()
            .push(&config.number);
        let ws = if receive_url.scheme() == "https" { "wss" } else { "ws" };
        receive_url
            .set_scheme(ws)
            .map_err(|()| anyhow::anyhow!("signal.url can't be used for a websocket"))?;
        let mut headers = reqwest::header::HeaderMap::new();
        let api_key = match &config.api_key {
            Some(key) => {
                let mut value = HeaderValue::from_str(key).context("signal.api_key")?;
                value.set_sensitive(true);
                Some(value)
            }
            None => None,
        };
        if let Some(key) = &api_key {
            headers.insert("x-api-key", key.clone());
        }
        Ok(Self {
            outbox: Outbox {
                http: reqwest::Client::builder()
                    .timeout(Duration::from_secs(60))
                    .default_headers(headers)
                    .build()
                    .context("creating HTTP client")?,
                send_url: config.url.join("v2/send").context("signal.url")?,
                number: config.number.clone(),
                sent: Arc::default(),
            },
            receive_url,
            api_key,
            number: config.number,
            conversation: None,
            last_message: None,
            pending: Vec::new(),
            applied: Vec::new(),
            skipped: Vec::new(),
        })
    }

    /// Connect to the receive websocket and answer messages until it closes.
    /// `backoff` is reset once connected.
    async fn listen(&mut self, state: &AppState, backoff: &mut Duration) -> anyhow::Result<()> {
        let mut req = self.receive_url.as_str().into_client_request().context("signal.url")?;
        if let Some(key) = &self.api_key {
            req.headers_mut().insert("x-api-key", key.clone());
        }
        let (mut ws, _) = tokio_tungstenite::connect_async(req)
            .await
            .context("connecting to the receive websocket (is MODE=json-rpc?)")?;
        tracing::info!("Signal bot on");
        *backoff = FIRST_BACKOFF;

        let mut ping = tokio::time::interval(PING_EVERY);
        ping.reset();
        loop {
            tokio::select! {
                frame = ws.next() => match frame {
                    Some(Ok(Message::Text(text))) => {
                        if let Some(message) = self.note_to_self(&text) {
                            tracing::info!("Signal message received");
                            self.handle(state, &message).await;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => return Ok(()),
                    // Pongs are sent for us; binary frames aren't used.
                    Some(Ok(_)) => {}
                    Some(Err(e)) => return Err(e).context("reading the receive websocket"),
                },
                _ = ping.tick() => ws.send(Message::Ping(Vec::new().into())).await.context("pinging")?,
            }
        }
    }

    /// The text of one received frame, if it's the user writing to Note to Self.
    fn note_to_self(&self, frame: &str) -> Option<String> {
        let received: Received = match serde_json::from_str(frame) {
            Ok(r) => r,
            Err(e) => {
                tracing::debug!(error = %e, "ignoring an unreadable Signal frame");
                return None;
            }
        };
        let (ts, text) = note_to_self(&self.number, received.envelope)?;
        (!ts.is_some_and(|t| self.outbox.sent_by_us(t))).then_some(text)
    }

    /// Answer as the instance owner: the bot is theirs alone, and acts on
    /// their calendar account.
    async fn handle(&mut self, state: &AppState, text: &str) {
        let started = Instant::now();
        let answer = match state.owner_state().await {
            Ok(owner) => self.answer(&owner, text).await,
            Err(e) => Err(e),
        };
        let reply = match answer {
            Ok(r) => r,
            Err(e) => format!("Sorry, that didn't work: {}.", error_text(&e)),
        };
        let answered = started.elapsed();
        match self.outbox.send(&reply).await {
            Ok(()) => tracing::info!(
                answer_ms = answered.as_millis() as u64,
                send_ms = (started.elapsed() - answered).as_millis() as u64,
                "Signal reply sent"
            ),
            Err(e) => tracing::error!(error = format!("{e:#}"), "could not send a Signal reply"),
        }
    }

    async fn answer(&mut self, state: &UserState, text: &str) -> Result<String, AppError> {
        let paused = self.last_message.is_none_or(|t| t.elapsed() >= IDLE);
        self.last_message = Some(Instant::now());
        if NEW.contains(&text.trim().trim_end_matches(['.', '!']).to_lowercase().as_str()) {
            self.forget();
            return Ok("OK, starting a new conversation.".into());
        }
        if !self.pending.is_empty() {
            match choice(text, self.pending.len()) {
                Some(Ok(picked)) => return Ok(self.decide(state, &picked).await),
                Some(Err(hint)) => return Ok(hint),
                None => {}
            }
        }
        let ai = state
            .ai
            .as_ref()
            .ok_or_else(|| AppError::BadRequest("the AI features are off".into()))?;

        // A new message instead of an answer: the listed proposals weren't applied.
        self.skipped.extend(self.pending.drain(..).map(|a| a.id().to_owned()));
        if paused {
            self.forget();
        }
        let id = self.conversation.as_deref().filter(|id| ai.has_conversation(id));
        if id.is_none() {
            self.applied.clear();
            self.skipped.clear();
        }
        let turn = ai
            .converse(state, Channel::Signal, id, text, &self.applied, &self.skipped)
            .await?;
        self.applied.clear();
        self.skipped.clear();
        self.conversation = Some(turn.conversation);
        self.pending = turn.actions;
        Ok(with_proposals(&turn.reply, &self.pending))
    }

    /// Start the next message in a new conversation, dropping any open proposals.
    fn forget(&mut self) {
        self.conversation = None;
        self.pending.clear();
        self.applied.clear();
        self.skipped.clear();
    }

    /// Apply the proposals numbered in `picked` (1-based); the rest are not applied.
    async fn decide(&mut self, state: &UserState, picked: &[usize]) -> String {
        let mut lines = Vec::new();
        for (i, action) in std::mem::take(&mut self.pending).iter().enumerate() {
            let id = action.id().to_owned();
            if !picked.contains(&(i + 1)) {
                self.skipped.push(id);
                continue;
            }
            match action.apply(state).await {
                Ok(note) => {
                    self.applied.push(id);
                    let note = note.map(|n| format!(" ({n})")).unwrap_or_default();
                    lines.push(format!("Done: {}{note}", action.summary()));
                }
                Err(e) => {
                    tracing::warn!(error = %e, "could not apply a proposal from Signal");
                    self.skipped.push(id);
                    lines.push(format!("Couldn't apply {}: {}.", action.summary(), error_text(&e)));
                }
            }
        }
        if lines.is_empty() {
            "OK, I've left everything as it is.".into()
        } else {
            lines.join("\n")
        }
    }
}

/// The reply, then the proposals numbered for the user to pick.
fn with_proposals(reply: &str, actions: &[Action]) -> String {
    let mut out = reply.trim().to_owned();
    if actions.is_empty() {
        if out.is_empty() {
            out = "(I had nothing to say to that.)".into();
        }
        return out;
    }
    if !out.is_empty() {
        out.push_str("\n\n");
    }
    for (i, a) in actions.iter().enumerate() {
        out.push_str(&format!("{}. {}\n", i + 1, a.summary()));
    }
    out.push_str(if actions.len() == 1 {
        "\nReply yes to apply it, or no."
    } else {
        "\nReply yes to apply all, the numbers you want (like 1 3), or no."
    });
    out
}

const YES: &[&str] = &[
    "yes", "y", "yep", "yeah", "yup", "ok", "okay", "sure", "apply", "apply all", "all", "do it",
    "go ahead", "yes please", "👍",
];
const NO: &[&str] = &["no", "n", "nope", "cancel", "skip", "none", "no thanks", "don't", "dont"];

/// Read an answer to `n` listed proposals: the 1-based numbers to apply (none for
/// "no"), a hint when the numbers are wrong, or `None` when it isn't an answer.
fn choice(text: &str, n: usize) -> Option<Result<Vec<usize>, String>> {
    let t = text.trim().trim_end_matches(['.', '!']).trim().to_lowercase();
    if YES.contains(&t.as_str()) {
        return Some(Ok((1..=n).collect()));
    }
    if NO.contains(&t.as_str()) {
        return Some(Ok(Vec::new()));
    }
    let rest = t.strip_prefix("apply").unwrap_or(&t);
    let tokens: Vec<&str> = rest
        .split(|c: char| c == ',' || c == '&' || c.is_whitespace())
        .filter(|s| !s.is_empty() && *s != "and")
        .collect();
    if tokens.is_empty() {
        return None;
    }
    let mut picked = Vec::new();
    for tok in tokens {
        let k: usize = tok.parse().ok()?;
        if k == 0 || k > n {
            let range = if n == 1 { "1".to_owned() } else { format!("1–{n}") };
            return Some(Err(format!("There's no number {k}. Reply {range}, yes or no.")));
        }
        if !picked.contains(&k) {
            picked.push(k);
        }
    }
    picked.sort_unstable();
    Some(Ok(picked))
}

/// An error as a short phrase for the user.
fn error_text(e: &AppError) -> String {
    match e {
        AppError::CalDav(caldav::Error::PreconditionFailed) => "it changed since I looked at it, so ask me again".into(),
        AppError::CalDav(caldav::Error::NotFound) => "it isn't there any more".into(),
        AppError::CalDav(e) => {
            tracing::error!(error = %e, "calendar server error");
            "the calendar server had a problem".into()
        }
        AppError::Internal(_) | AppError::Session(_) => {
            tracing::error!(error = %e, "internal error");
            "something went wrong on the server".into()
        }
        other => other.to_string(),
    }
}

/// The timestamp `/v2/send` reports: `{"timestamp": "…"}`, or a list of those
/// (one per recipient) in newer versions; as a string or a number.
fn sent_timestamp(sent: &Value) -> Option<u64> {
    let ts = match sent {
        Value::Array(all) => &all.first()?["timestamp"],
        one => &one["timestamp"],
    };
    ts.as_u64().or_else(|| ts.as_str()?.parse().ok())
}

async fn checked(res: reqwest::Response) -> anyhow::Result<reqwest::Response> {
    let status = res.status();
    if status.is_success() {
        return Ok(res);
    }
    let body = res.text().await.unwrap_or_default();
    bail!("signal-cli-rest-api answered {status}: {body}")
}

// ---- what the receive endpoint returns (only the parts read here) ----

#[derive(Deserialize)]
struct Received {
    envelope: Envelope,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    source_number: Option<String>,
    source_uuid: Option<String>,
    sync_message: Option<SyncMessage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncMessage {
    sent_message: Option<SentMessage>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SentMessage {
    destination: Option<String>,
    destination_number: Option<String>,
    destination_uuid: Option<String>,
    timestamp: Option<u64>,
    message: Option<String>,
    group_info: Option<Value>,
}

/// `(timestamp, text)` of a message the account's owner sent to Note to Self
/// from another of their devices; `None` for anything else.
fn note_to_self(number: &str, env: Envelope) -> Option<(Option<u64>, String)> {
    if env.source_number.as_deref() != Some(number) {
        return None;
    }
    let sent = env.sync_message?.sent_message?;
    let to_self = sent.destination_number.as_deref() == Some(number)
        || sent.destination.as_deref() == Some(number)
        || (sent.destination_uuid.is_some() && sent.destination_uuid == env.source_uuid);
    if !to_self || sent.group_info.is_some() {
        return None;
    }
    let text = sent.message?.trim().to_owned();
    (!text.is_empty()).then_some((sent.timestamp, text))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "+64211234567";

    fn read(v: Value) -> Option<(Option<u64>, String)> {
        let r: Received = serde_json::from_value(v).unwrap();
        note_to_self(ME, r.envelope)
    }

    #[test]
    fn only_note_to_self_from_the_owner_is_read() {
        let sync = |destination: &str, extra: Value| {
            let mut sent = json!({ "destination": destination, "destinationNumber": destination, "timestamp": 42, "message": " hi " });
            sent.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            json!({ "envelope": { "sourceNumber": ME, "sourceUuid": "u1", "syncMessage": { "sentMessage": sent } }, "account": ME })
        };
        assert_eq!(read(sync(ME, json!({}))), Some((Some(42), "hi".into())));
        // Sent to someone else, or to a group.
        assert_eq!(read(sync("+6499999999", json!({}))), None);
        assert_eq!(read(sync(ME, json!({ "groupInfo": { "groupId": "g" } }))), None);
        // Only a uuid for the destination.
        assert!(read(json!({ "envelope": { "sourceNumber": ME, "sourceUuid": "u1",
            "syncMessage": { "sentMessage": { "destinationUuid": "u1", "message": "x" } } } })).is_some());
        // Someone else writing to the user.
        assert_eq!(read(json!({ "envelope": { "sourceNumber": "+6499999999", "dataMessage": { "message": "hi" } } })), None);
        // Receipts and typing have no sent message.
        assert_eq!(read(json!({ "envelope": { "sourceNumber": ME, "receiptMessage": {} } })), None);
    }

    #[test]
    fn reads_the_sent_timestamp() {
        assert_eq!(sent_timestamp(&json!([{ "timestamp": "1796209046881" }])), Some(1796209046881));
        assert_eq!(sent_timestamp(&json!({ "timestamp": 42 })), Some(42));
        assert_eq!(sent_timestamp(&json!({})), None);
    }

    #[test]
    fn answers_to_proposals() {
        assert_eq!(choice("Yes!", 3), Some(Ok(vec![1, 2, 3])));
        assert_eq!(choice("no", 3), Some(Ok(vec![])));
        assert_eq!(choice("3, 1 and 1", 3), Some(Ok(vec![1, 3])));
        assert_eq!(choice("apply 2", 3), Some(Ok(vec![2])));
        assert!(matches!(choice("4", 3), Some(Err(_))));
        assert_eq!(choice("what about friday?", 3), None);
        assert_eq!(choice("move 2 meetings", 3), None);
    }
}
