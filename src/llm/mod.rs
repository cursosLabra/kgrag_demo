//! The connection to a Large Language Model (LLM).
//!
//! The rest of the code uses only the `Llm` trait.
//! Thus it is easy to change the LLM.
//!
//! The parts:
//! - `ollama`: the client for a local Ollama server.
//! - `openai`: the client for any server with the OpenAI chat API.
//!   Many services use this API: OpenAI, Groq, Mistral, OpenRouter,
//!   LM Studio, llama.cpp, vLLM, Gemini and also Ollama.
//! - `anthropic`: the client for the Anthropic Messages API.
//! - `config`: the settings from the environment variables (`LlmConfig`, `LLM_MODELS`).
//! - `models`: the list of the models that the app can use.
//! - `debug`: the debug tool that sends one test request and shows all the details.

use crate::error::{Error, Result};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

mod anthropic;
mod config;
pub mod debug;
pub mod models;
mod ollama;
mod openai;
#[cfg(test)]
mod tests;

pub use anthropic::{ANTHROPIC_MAX_TOKENS, Anthropic};
pub use config::{LlmConfig, ModelSpec, Provider, model_specs};
pub use models::{Model, ModelList};
pub use ollama::Ollama;
pub use openai::OpenAiCompatible;

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    System,
    User,
    Assistant,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
        }
    }
}

/// One message of a conversation with the LLM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

impl Message {
    pub fn system(content: impl Into<String>) -> Self {
        Message {
            role: Role::System,
            content: content.into(),
        }
    }
    pub fn user(content: impl Into<String>) -> Self {
        Message {
            role: Role::User,
            content: content.into(),
        }
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        Message {
            role: Role::Assistant,
            content: content.into(),
        }
    }
}

/// Numbers about one call to the LLM. They show where the time goes.
/// The server sends these numbers. Some servers send fewer numbers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Usage {
    /// The number of tokens in the prompt (the input).
    pub prompt_tokens: Option<u64>,
    /// The number of tokens that the model wrote (the output).
    pub output_tokens: Option<u64>,
    /// The time to load the model into memory. Only Ollama sends it.
    pub load_ms: Option<u64>,
    /// The time to read the prompt. Only Ollama sends it.
    pub prompt_ms: Option<u64>,
    /// The time to write the output. Only Ollama sends it.
    pub output_ms: Option<u64>,
    /// The length of the hidden "thinking" text, in characters. Zero if the model did not think.
    pub thinking_chars: usize,
}

/// Write milliseconds as seconds, for example `1.25 s`.
pub fn seconds(ms: u64) -> String {
    format!("{:.2} s", ms as f64 / 1000.0)
}

impl Usage {
    /// A short text for people, for example
    /// `load 0.00 s · prompt 950 tokens in 0.80 s · output 60 tokens in 1.20 s (50 tokens/s) · no thinking`.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        if let Some(ms) = self.load_ms {
            parts.push(format!("load {}", seconds(ms)));
        }
        let count = |n: Option<u64>| n.map(|n| format!("{n} tokens")).unwrap_or_else(|| "? tokens".into());
        let prompt = match self.prompt_ms {
            Some(ms) => format!("prompt {} in {}", count(self.prompt_tokens), seconds(ms)),
            None => format!("prompt {}", count(self.prompt_tokens)),
        };
        parts.push(prompt);
        let mut output = format!("output {}", count(self.output_tokens));
        if let Some(ms) = self.output_ms {
            output += &format!(" in {}", seconds(ms));
            if let (Some(n), true) = (self.output_tokens, ms > 0) {
                output += &format!(" ({:.0} tokens/s)", n as f64 * 1000.0 / ms as f64);
            }
        }
        parts.push(output);
        parts.push(match self.thinking_chars {
            0 => "no thinking".to_string(),
            n => format!("thinking {n} characters"),
        });
        parts.join(" · ")
    }
}

/// The reply of the LLM: the text and the numbers about the call.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reply {
    pub text: String,
    pub usage: Usage,
}

impl Reply {
    /// A reply with only text. Fakes use it.
    pub fn text(text: impl Into<String>) -> Self {
        Reply {
            text: text.into(),
            usage: Usage::default(),
        }
    }
}

/// Remove the `<think>...</think>` parts from a text.
/// Return the clean text and the length of the removed thinking text.
pub fn split_thinking(text: &str) -> (String, usize) {
    let mut clean = String::new();
    let mut thinking = 0;
    let mut rest = text;
    while let Some(start) = rest.find("<think>") {
        clean += &rest[..start];
        let after = &rest[start + "<think>".len()..];
        match after.find("</think>") {
            Some(end) => {
                thinking += after[..end].trim().chars().count();
                rest = &after[end + "</think>".len()..];
            }
            None => {
                // The model did not close the tag. All the rest is thinking.
                thinking += after.trim().chars().count();
                rest = "";
            }
        }
    }
    clean += rest;
    (clean.trim().to_string(), thinking)
}

fn ns_to_ms(value: &Value) -> Option<u64> {
    value.as_u64().map(|ns| ns / 1_000_000)
}

/// A Large Language Model that can continue a conversation.
#[async_trait]
pub trait Llm: Send + Sync {
    /// Send the messages. Get the next message and the numbers about the call.
    async fn chat(&self, messages: &[Message]) -> Result<Reply>;

    /// Load the model and read the prompt, but write almost nothing.
    /// Then the next call with the same start of the prompt is faster.
    /// The default does nothing. Only a local server (Ollama) needs it.
    async fn warm_up(&self, _messages: &[Message]) -> Result<Usage> {
        Ok(Usage::default())
    }
    /// A short name for people, for example "ollama / llama3.2".
    fn name(&self) -> String;
}

fn messages_json(messages: &[Message]) -> Value {
    messages
        .iter()
        .map(|m| json!({"role": m.role.as_str(), "content": m.content}))
        .collect()
}

/// Find the error message in a JSON answer. APIs send it in different forms:
/// - `{"error": "text"}` (Ollama)
/// - `{"error": {"message": "text"}}` (OpenAI, Anthropic)
/// - `[{"error": {"message": "text"}}]` (Gemini, OpenAI-compatible endpoint)
pub fn error_message(json: &Value) -> Option<String> {
    let json = match json {
        Value::Array(items) => items.first()?,
        other => other,
    };
    let error = &json["error"];
    let text = error["message"].as_str().or(error.as_str())?;
    // Gemini also gives a status name, like INVALID_ARGUMENT.
    Some(match error["status"].as_str().or(error["type"].as_str()) {
        Some(status) => format!("{text} ({status})"),
        None => text.to_string(),
    })
}

/// Read the answer of an LLM API as JSON.
/// If the HTTP status is an error, the error tells the status and the message of the API.
pub async fn read_json(response: reqwest::Response) -> Result<Value> {
    let status = response.status();
    let text = response.text().await?;
    let json: Option<Value> = serde_json::from_str(&text).ok();
    if status.is_success() {
        return json.ok_or_else(|| Error::new(format!("The LLM API did not send JSON: {}", short(&text))));
    }
    let message = json.as_ref().and_then(error_message).unwrap_or_else(|| short(&text));
    Err(Error::new(format!("The LLM API answered HTTP {status}: {message}")))
}

/// The start of a long text, on one line.
fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(300) {
        Some((i, _)) => format!("{}...", &line[..i]),
        None => line,
    }
}

fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        // Local models on a laptop can be slow.
        .timeout(Duration::from_secs(300))
        .build()
        .expect("the HTTP client must start")
}

// ----- Ollama -----
