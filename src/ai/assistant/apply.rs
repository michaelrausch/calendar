//! Applying a proposal on the server, for channels without a browser (Signal).
//! It makes the same write the browser would, guarded by the same ETag, so a
//! change made since the assistant looked at the item is refused.

use crate::{api::write, error::AppError, state::UserState};

use super::{super::local_text, Action, propose::Change};

impl Action {
    /// Make the change. Returns a note worth telling the user, if any
    /// (e.g. a repeating task's next date).
    pub(crate) async fn apply(&self, state: &UserState) -> Result<Option<String>, AppError> {
        let p = &self.proposal;
        let calendar = p.calendar.clone();
        let target = || -> Result<(String, &str), AppError> {
            let resource = p
                .resource
                .clone()
                .ok_or_else(|| AppError::BadRequest("this change names no item".into()))?;
            let etag = p.etag.as_deref().ok_or_else(|| {
                AppError::BadRequest("the calendar server gave no version for this item, so it can't be changed safely".into())
            })?;
            Ok((resource, etag))
        };

        match &p.change {
            Change::CreateEvent(body) => {
                write::save_new_event(state, calendar, body).await?;
            }
            Change::UpdateEvent(body) => {
                let (resource, etag) = target()?;
                write::save_event(state, calendar, resource, etag, body).await?;
            }
            Change::CreateTodo(fields) => {
                write::save_new_todo(state, calendar, fields).await?;
            }
            Change::UpdateTodo(body) => {
                let (resource, etag) = target()?;
                write::save_todo(state, calendar, resource, etag, body).await?;
            }
            Change::CompleteTodo(body) => {
                let (resource, etag) = target()?;
                let done = write::save_completed(state, calendar, resource, etag, body.done).await?;
                if let Some(next) = done.next_due {
                    return Ok(Some(format!("next due {}", local_text(next))));
                }
            }
            Change::DeleteEvent | Change::DeleteTodo => {
                let (resource, etag) = target()?;
                write::remove(state, &calendar, &resource, etag).await?;
            }
        }
        Ok(None)
    }
}
