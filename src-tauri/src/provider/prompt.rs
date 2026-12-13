//! What a server asks during a login beyond the saved sign-in, such as a
//! second-factor code, and who answers it.
//!
//! A login that needs answers asks through an [`Asker`], which shows the
//! questions to the person. Work nobody is waiting on, such as a scheduled
//! connection check, runs [`quietly`]: a login there that needs answers
//! fails as [`ErrorKind::RemoteSignInNeeded`](crate::error::ErrorKind)
//! rather than asking.

use std::future::Future;

use async_trait::async_trait;
use serde::Serialize;

/// One round of questions from a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Questions {
    /// What the server calls this round, often nothing.
    pub name: String,
    /// What the server says to do, often nothing.
    pub instruction: String,
    pub prompts: Vec<Question>,
}

/// One question, such as `Verification code:`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    pub text: String,
    /// Whether the answer may be shown as it's typed.
    pub echo: bool,
}

/// Why a round of questions got no answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unanswered {
    /// The person cancelled, or asked again too soon after cancelling.
    Cancelled,
    /// Nobody answered in time.
    TimedOut,
}

/// Puts a server's questions to the person.
#[async_trait]
pub trait Asker: Send + Sync {
    /// Asks `questions` for the remote `remote`, giving one answer per
    /// question. Dropping the future withdraws the questions.
    async fn ask(&self, remote: &str, questions: Questions) -> Result<Vec<String>, Unanswered>;

    /// Lets the remote `remote` ask again at once: the person signs in on
    /// purpose, after questions went unanswered.
    fn allow(&self, _remote: &str) {}
}

tokio::task_local! {
    static ASKING: bool;
}

/// Runs `work` so that no login in it asks the person anything.
pub async fn quietly<F: Future>(work: F) -> F::Output {
    ASKING.scope(false, work).await
}

/// Runs `work` as asking was decided earlier, `may` saying whether it may
/// ask, whichever task drives it.
pub async fn as_decided<F: Future>(may: bool, work: F) -> F::Output {
    ASKING.scope(may, work).await
}

/// Whether a login made now may ask the person: anywhere but inside
/// [`quietly`].
pub fn may_ask() -> bool {
    ASKING.try_with(|may| *may).unwrap_or(true)
}
