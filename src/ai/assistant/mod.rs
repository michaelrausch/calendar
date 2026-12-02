//! `POST /api/ai/chat`: an assistant that can look at the calendar and propose
//! changes ("move my Friday meetings to next week", "when am I free for two
//! hours?").
//!
//! The reading tools ([`tools`]) run here. The writing tools ([`propose`])
//! don't write: each one checks its input and returns an [`Action`] that the
//! browser shows as a card, and only the cards the user applies are sent,
//! through the normal write API with the item's ETag. Conversations live in
//! memory for a couple of hours.
//!
//! The Signal bot ([`crate::signal`]) talks to the same assistant through
//! [`Ai::converse`], and applies the proposals the user confirms with
//! [`Action::apply`].

mod apply;
mod propose;
mod tools;

use std::{
    collections::HashMap,
    ops::{Deref, DerefMut},
    sync::PoisonError,
    time::{Duration, Instant},
};

use axum::{Json, extract::State};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};

use crate::{edit::check_required, error::AppError, state::AppState};

use super::{Ai, ai, now_text};
use propose::{Proposal, Seen, seen_key};
pub(crate) use tools::MOCHI;

/// Model turns per user message (each may call several tools).
const MAX_STEPS: usize = 12;
const MAX_MESSAGE: usize = 4_000;
const IDLE: Duration = Duration::from_secs(2 * 60 * 60);
const MAX_CONVERSATIONS: usize = 20;

// ---- conversations ----

#[derive(Default)]
pub struct Conversation {
    messages: Vec<Value>,
    /// Items the model has listed, by `calendar/resource`: what proposals may refer to.
    seen: HashMap<String, Seen>,
    /// What was proposed, by action id, to tell the model what happened to it.
    proposed: HashMap<String, Proposed>,
    next_action: usize,
}

struct Proposed {
    summary: String,
    /// The `seen` key of the item it changes (none for a new item).
    target: Option<String>,
}

/// A conversation in the store: waiting for the next message, or lent to the
/// request working on one.
pub enum Entry {
    Idle { conversation: Conversation, touched: Instant },
    Busy,
}

/// A conversation lent to one request. Dropping it puts the conversation back,
/// also when the request fails or the client goes away mid-answer.
struct Lease<'a> {
    ai: &'a Ai,
    id: String,
    conversation: Conversation,
}

impl Ai {
    /// Whether conversation `id` is still kept (not expired or evicted).
    pub(crate) fn has_conversation(&self, id: &str) -> bool {
        let all = self.conversations.lock().unwrap_or_else(PoisonError::into_inner);
        match all.get(id) {
            Some(Entry::Idle { touched, .. }) => touched.elapsed() < IDLE,
            Some(Entry::Busy) => true,
            None => false,
        }
    }

    /// Lend out a conversation (a new one when `id` is `None`).
    fn lease(&self, id: Option<&str>) -> Result<Lease<'_>, AppError> {
        let mut all = self.conversations.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, e| !matches!(e, Entry::Idle { touched, .. } if touched.elapsed() >= IDLE));
        let (id, conversation) = match id {
            Some(id) => match all.get(id) {
                None => {
                    return Err(AppError::BadRequest(
                        "this conversation has expired; start a new one".into(),
                    ));
                }
                Some(Entry::Busy) => {
                    return Err(AppError::BadRequest(
                        "still answering your last message; wait for it to finish".into(),
                    ));
                }
                Some(Entry::Idle { .. }) => match all.insert(id.to_owned(), Entry::Busy) {
                    Some(Entry::Idle { conversation, .. }) => (id.to_owned(), conversation),
                    _ => unreachable!("just matched as idle"),
                },
            },
            None => {
                if all.len() >= MAX_CONVERSATIONS {
                    let oldest = all
                        .iter()
                        .filter_map(|(k, e)| match e {
                            Entry::Idle { touched, .. } => Some((k, touched)),
                            Entry::Busy => None,
                        })
                        .min_by_key(|(_, touched)| **touched)
                        .map(|(k, _)| k.clone());
                    if let Some(k) = oldest {
                        all.remove(&k);
                    }
                }
                let id = uuid::Uuid::new_v4().to_string();
                all.insert(id.clone(), Entry::Busy);
                (id, Conversation { next_action: 1, ..Conversation::default() })
            }
        };
        Ok(Lease { ai: self, id, conversation })
    }
}

impl Drop for Lease<'_> {
    fn drop(&mut self) {
        let conversation = std::mem::take(&mut self.conversation);
        self.ai
            .conversations
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(self.id.clone(), Entry::Idle { conversation, touched: Instant::now() });
    }
}

impl Deref for Lease<'_> {
    type Target = Conversation;
    fn deref(&self) -> &Conversation {
        &self.conversation
    }
}

impl DerefMut for Lease<'_> {
    fn deref_mut(&mut self) -> &mut Conversation {
        &mut self.conversation
    }
}

// ---- the endpoint ----

/// A proposed change, applied by the browser with the matching API call.
#[derive(Debug, Serialize)]
pub struct Action {
    id: String,
    #[serde(flatten)]
    proposal: Proposal,
}

impl Action {
    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    /// One line saying what it changes.
    pub(crate) fn summary(&self) -> &str {
        &self.proposal.summary
    }
}

/// Where the user is talking to the assistant; the prompt says how proposals reach them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Channel {
    Web,
    Signal,
}

/// The assistant's answer to one message.
pub(crate) struct Turn {
    pub conversation: String,
    pub reply: String,
    pub actions: Vec<Action>,
}

#[derive(Deserialize)]
pub struct ChatRequest {
    /// Omit to start a conversation.
    conversation: Option<String>,
    message: String,
    /// Ids of proposed changes the user applied since the last message.
    #[serde(default)]
    applied: Vec<String>,
    /// Ids of proposed changes the user dismissed.
    #[serde(default)]
    skipped: Vec<String>,
}

#[derive(Serialize)]
pub struct ChatResponse {
    conversation: String,
    reply: String,
    actions: Vec<Action>,
}

pub async fn chat(
    State(state): State<AppState>,
    Json(req): Json<ChatRequest>,
) -> Result<Json<ChatResponse>, AppError> {
    let turn = ai(&state)?
        .converse(&state, Channel::Web, req.conversation.as_deref(), &req.message, &req.applied, &req.skipped)
        .await?;
    Ok(Json(ChatResponse { conversation: turn.conversation, reply: turn.reply, actions: turn.actions }))
}

impl Ai {
    /// Answer one user message in conversation `id` (a new one when `None`).
    /// `applied` and `skipped` are ids of earlier proposals and what the user did with them.
    pub(crate) async fn converse(
        &self,
        state: &AppState,
        channel: Channel,
        id: Option<&str>,
        message: &str,
        applied: &[String],
        skipped: &[String],
    ) -> Result<Turn, AppError> {
        check_required(message, MAX_MESSAGE, "the message")?;
        let mut conv = self.lease(id)?;

        let note = conv.note(state, applied, skipped);
        drop_old_listings(&mut conv.messages);
        push_user_text(&mut conv.messages, format!("{note}\n\n{}", message.trim()));

        // On failure the conversation still goes back (when `conv` drops), so the user can retry in it.
        let (reply, actions) = run(state, self, channel, &mut conv).await?;
        Ok(Turn { conversation: conv.id.clone(), reply, actions })
    }
}

impl Conversation {
    /// The app's note before the user's text: the time, and what happened to the proposals.
    fn note(&mut self, state: &AppState, applied: &[String], skipped: &[String]) -> String {
        let summaries = |ids: &[String]| {
            ids.iter()
                .filter_map(|i| self.proposed.get(i))
                .map(|p| p.summary.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        };
        let mut note = format!("[Now: {}.", now_text(state.timezone));
        let (a, s) = (summaries(applied), summaries(skipped));
        if !a.is_empty() {
            note.push_str(&format!(
                " The user applied: {a}. List those items again before proposing further changes to them."
            ));
        }
        if !s.is_empty() {
            note.push_str(&format!(" The user did not apply: {s}."));
        }
        note.push(']');

        // An applied change gives the item a new ETag (and maybe a new calendar), so what was
        // seen of it is out of date: make the model list it again rather than propose a stale edit.
        for id in applied {
            if let Some(key) = self.proposed.get(id).and_then(|p| p.target.as_ref()) {
                self.seen.remove(key);
            }
        }
        note
    }

    fn record(&mut self, proposal: Proposal) -> Action {
        let id = format!("a{}", self.next_action);
        self.next_action += 1;
        self.proposed.insert(
            id.clone(),
            Proposed {
                summary: proposal.summary.clone(),
                target: proposal.resource.as_ref().map(|r| seen_key(&proposal.calendar, r)),
            },
        );
        Action { id, proposal }
    }
}

/// Tool results longer than this (the listings) are dropped from earlier turns;
/// shorter ones, like "Proposed to the user: …", stay.
const KEEP_RESULT: usize = 300;
const DROPPED: &str = "[Removed to save space; it may be out of date. Look it up again if you need it.]";

/// Before a new user message: replace the listings from earlier turns, which are
/// most of a conversation's size, with a note. The text of the conversation
/// stays, and the items listed stay in `seen`, so proposals about them still work.
fn drop_old_listings(messages: &mut [Value]) {
    for m in messages.iter_mut().filter(|m| m["role"] == "user") {
        let Some(blocks) = m["content"].as_array_mut() else { continue };
        for b in blocks.iter_mut().filter(|b| b["type"] == "tool_result") {
            if b["content"].as_str().is_some_and(|c| c.len() > KEEP_RESULT) {
                b["content"] = json!(DROPPED);
            }
        }
    }
}

/// Add the user's text. After a turn that ended on tool results (the step
/// limit), the text joins that message so user and assistant still alternate.
fn push_user_text(messages: &mut Vec<Value>, text: String) {
    if let Some(last) = messages.last_mut()
        && last["role"] == "user"
        && let Some(blocks) = last["content"].as_array_mut()
    {
        blocks.push(json!({ "type": "text", "text": text }));
        return;
    }
    messages.push(json!({ "role": "user", "content": [{ "type": "text", "text": text }] }));
}

/// The model–tool loop for one user message.
async fn run(
    state: &AppState,
    ai: &Ai,
    channel: Channel,
    conv: &mut Conversation,
) -> Result<(String, Vec<Action>), AppError> {
    let system = tools::system(state.timezone.name(), channel);
    let definitions = tools::definitions();
    let mut actions = Vec::new();
    let mut said = Vec::new();

    for _ in 0..MAX_STEPS {
        let msg = ai
            .claude
            .send("assistant", json!({
                "max_tokens": 16000,
                "system": system,
                "tools": definitions,
                "messages": conv.messages,
                "output_config": { "effort": "medium" },
                "cache_control": { "type": "ephemeral" },
            }))
            .await?;
        // The whole content goes back unchanged (thinking blocks included).
        conv.messages
            .push(json!({ "role": "assistant", "content": msg.content }));

        if msg.refused() {
            return Ok(("Sorry, I can't help with that request.".into(), actions));
        }
        let text = msg.text();
        if !text.is_empty() {
            said.push(text);
        }
        let calls = msg.tool_uses();
        if msg.stop_reason.as_deref() != Some("tool_use") || calls.is_empty() {
            if msg.stop_reason.as_deref() == Some("max_tokens") {
                said.push("(My answer was cut off.)".into());
            }
            return Ok((said.join("\n\n"), actions));
        }

        let mut results = Vec::new();
        for (tool_id, name, input) in calls {
            let (content, is_error) = match call(state, conv, &name, &input).await {
                Ok(Output::Text(t)) => (t, false),
                Ok(Output::Proposed(a)) => {
                    let t = format!(
                        "Proposed to the user: {}. It is applied only if they accept it.",
                        a.proposal.summary
                    );
                    actions.push(*a);
                    (t, false)
                }
                Err(e) => (e, true),
            };
            results.push(json!({
                "type": "tool_result",
                "tool_use_id": tool_id,
                "content": content,
                "is_error": is_error,
            }));
        }
        conv.messages
            .push(json!({ "role": "user", "content": results }));
    }
    said.push("(I stopped after too many steps; tell me if I should carry on.)".into());
    Ok((said.join("\n\n"), actions))
}

enum Output {
    Text(String),
    Proposed(Box<Action>),
}

/// Run one tool call; an `Err` goes back to the model as a tool error.
async fn call(
    state: &AppState,
    conv: &mut Conversation,
    name: &str,
    input: &Value,
) -> Result<Output, String> {
    if let Some(out) = tools::read(state, &mut conv.seen, name, input).await {
        return out.map(Output::Text);
    }
    if !propose::TOOLS.contains(&name) {
        return Err(format!("unknown tool {name}"));
    }
    let calendars = state.caldav.list_calendars().await.map_err(|e| e.to_string())?;
    let proposal = propose::propose(&conv.seen, &calendars, name, input)?;
    Ok(Output::Proposed(Box::new(conv.record(proposal))))
}

/// A tool's input as its typed form; the error goes back to the model.
fn parse<T: DeserializeOwned>(input: &Value) -> Result<T, String> {
    T::deserialize(input).map_err(|e| format!("invalid input: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_is_lent_to_one_request_at_a_time() {
        let ai = Ai::new(&crate::config::AiConfig { api_key: "k".into(), model: "m".into() }).unwrap();
        let err = |r: Result<Lease, AppError>| r.err().map(|e| e.to_string()).unwrap_or_default();

        let first = ai.lease(None).unwrap();
        let id = first.id.clone();
        assert!(err(ai.lease(Some(&id))).contains("still answering"));
        drop(first);
        let mut again = ai.lease(Some(&id)).unwrap();
        again.next_action = 7;
        drop(again);
        assert_eq!(ai.lease(Some(&id)).unwrap().next_action, 7);
        assert!(err(ai.lease(Some("nope"))).contains("expired"));
    }

    #[test]
    fn old_listings_are_dropped() {
        let long = "x".repeat(KEEP_RESULT + 1);
        let mut m = vec![
            json!({ "role": "user", "content": [{ "type": "text", "text": long }] }),
            json!({ "role": "assistant", "content": [{ "type": "tool_use", "id": "t1" }, { "type": "tool_use", "id": "t2" }] }),
            json!({ "role": "user", "content": [
                { "type": "tool_result", "tool_use_id": "t1", "content": long },
                { "type": "tool_result", "tool_use_id": "t2", "content": "Proposed to the user: x." }
            ] }),
        ];
        drop_old_listings(&mut m);
        assert_eq!(m[0]["content"][0]["text"], long);
        assert_eq!(m[2]["content"][0]["content"], DROPPED);
        assert_eq!(m[2]["content"][0]["tool_use_id"], "t1");
        assert_eq!(m[2]["content"][1]["content"], "Proposed to the user: x.");
    }

    #[test]
    fn user_text_joins_trailing_tool_results() {
        let mut m = vec![json!({ "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "t", "content": "x" }] })];
        push_user_text(&mut m, "hi".into());
        assert_eq!(m.len(), 1);
        assert_eq!(m[0]["content"][1]["text"], "hi");
        m.push(json!({ "role": "assistant", "content": [] }));
        push_user_text(&mut m, "again".into());
        assert_eq!(m.len(), 3);
    }
}
