//! Questions a running agent asks the user mid-run (the `question` tool of OpenCode / Kilo).
//!
//! A backend that can surface such questions receives a [`QuestionSink`] in its
//! `RunRequest`. For every pending question it sends one [`QuestionAsk`]; whoever
//! holds the receiving end (the TUI) shows it and answers through `reply`. Dropping
//! `reply` without sending counts as a dismissal.

use serde::Deserialize;
use tokio::sync::{mpsc, oneshot};

use crate::backends::BackendKind;

/// One selectable choice of a question.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
}

/// One question inside a request (a request can carry several, shown as tabs).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct QuestionPrompt {
    pub question: String,
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    #[serde(default)]
    pub multiple: bool,
    /// Whether a free-form "Type your own answer" choice is offered (OpenCode's default).
    #[serde(default = "default_custom")]
    pub custom: bool,
}

fn default_custom() -> bool {
    true
}

/// The user's response to a question request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestionReply {
    /// One list of picked labels (or typed text) per question, in question order.
    Answers(Vec<Vec<String>>),
    /// The user dismissed the request without answering.
    Dismiss,
}

/// A pending question request waiting for the user.
#[derive(Debug)]
pub struct QuestionAsk {
    pub backend: BackendKind,
    pub questions: Vec<QuestionPrompt>,
    pub reply: oneshot::Sender<QuestionReply>,
}

/// Where a backend delivers the questions its agent asks.
pub type QuestionSink = mpsc::UnboundedSender<QuestionAsk>;
