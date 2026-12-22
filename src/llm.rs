//! The connection to a Large Language Model (LLM).
//!
//! The rest of the code uses only the `Llm` trait.
//! Thus it is easy to change the LLM.
//!
//! We have two clients:
//! - `Ollama` calls a local Ollama server.
//! - `OpenAiCompatible` calls any server with the OpenAI chat API.
//!   Many services use this API: OpenAI, Groq, Mistral, OpenRouter,
//!   LM Studio, llama.cpp, vLLM, Gemini, Anthropic and also Ollama.

use crate::error::{Error, Result};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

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

/// A client for a local Ollama server.
pub struct Ollama {
    http: reqwest::Client,
    base_url: String,
    model: String,
    /// How long Ollama keeps the model in memory after a call, for example `30m`.
    keep_alive: String,
    /// `Some(false)` asks a "thinking" model not to think. `None` uses the default of the model.
    think: Option<bool>,
}

impl Ollama {
    pub fn new(base_url: &str, model: &str) -> Self {
        Ollama {
            http: http_client(),
            base_url: base_url.trim_end_matches('/').to_string(),
            model: model.to_string(),
            keep_alive: "30m".to_string(),
            think: None,
        }
    }

    /// Change the `keep_alive` and `think` options.
    pub fn with_options(mut self, keep_alive: &str, think: Option<bool>) -> Self {
        self.keep_alive = keep_alive.to_string();
        self.think = think;
        self
    }

    /// The JSON body for the `/api/chat` endpoint.
    pub fn request_body(&self, messages: &[Message]) -> Value {
        let mut body = json!({
            "model": self.model,
            "messages": messages_json(messages),
            "stream": false,
            "keep_alive": self.keep_alive,
            "options": {"temperature": 0}
        });
        if let Some(think) = self.think {
            body["think"] = json!(think);
        }
        body
    }

    /// The JSON body for a warm-up call: the model writes only one token.
    pub fn warm_up_body(&self, messages: &[Message]) -> Value {
        let mut body = self.request_body(messages);
        body["options"]["num_predict"] = json!(1);
        body
    }

    async fn post(&self, body: &Value) -> Result<Reply> {
        let url = format!("{}/api/chat", self.base_url);
        let response = self.http.post(&url).json(body).send().await.map_err(|e| {
            Error::new(format!(
                "Cannot connect to Ollama at {}. Is Ollama running? ({e})",
                self.base_url
            ))
        })?;
        let json = read_json(response).await?;
        Self::parse_response(&json)
    }

    /// Get the text and the numbers from the JSON answer of Ollama.
    pub fn parse_response(json: &Value) -> Result<Reply> {
        if let Some(error) = json["error"].as_str() {
            return Err(Error::new(format!("Ollama error: {error}")));
        }
        let content = json["message"]["content"]
            .as_str()
            .ok_or_else(|| Error::new("The answer of Ollama has no message."))?;
        let (text, tag_thinking) = split_thinking(content);
        let field_thinking = json["message"]["thinking"].as_str().map(|t| t.trim().chars().count());
        let usage = Usage {
            prompt_tokens: json["prompt_eval_count"].as_u64(),
            output_tokens: json["eval_count"].as_u64(),
            load_ms: ns_to_ms(&json["load_duration"]),
            prompt_ms: ns_to_ms(&json["prompt_eval_duration"]),
            output_ms: ns_to_ms(&json["eval_duration"]),
            thinking_chars: tag_thinking + field_thinking.unwrap_or(0),
        };
        Ok(Reply { text, usage })
    }
}

#[async_trait]
impl Llm for Ollama {
    async fn chat(&self, messages: &[Message]) -> Result<Reply> {
        self.post(&self.request_body(messages)).await
    }

    async fn warm_up(&self, messages: &[Message]) -> Result<Usage> {
        Ok(self.post(&self.warm_up_body(messages)).await?.usage)
    }

    fn name(&self) -> String {
        format!("ollama / {}", self.model)
    }
}

// ----- OpenAI-compatible APIs -----

/// A client for any server with the OpenAI "chat completions" API.
pub struct OpenAiCompatible {
    http: reqwest::Client,
    base_url: String,
    model: String,
    api_key: Option<String>,
    /// The name of the service in the page, for example "openai" or "gemini".
    label: String,
    /// For reasoning models: "none", "minimal", "low", "medium" or "high".
    reasoning_effort: Option<String>,
}

impl OpenAiCompatible {
    /// `base_url` is the part before `/chat/completions`,
    /// for example `https://api.openai.com/v1`.
    pub fn new(base_url: &str, model: &str, api_key: Option<String>) -> Self {
        OpenAiCompatible {
            http: http_client(),
            base_url: base_url.trim_end_matches('/').to_string(),
            model: model.to_string(),
            api_key,
            label: "openai-compatible".to_string(),
            reasoning_effort: None,
        }
    }

    /// Set the name of the service and the reasoning effort.
    pub fn with_options(mut self, label: &str, reasoning_effort: Option<String>) -> Self {
        self.label = label.to_string();
        self.reasoning_effort = reasoning_effort;
        self
    }

    /// The JSON body for the `/chat/completions` endpoint.
    pub fn request_body(&self, messages: &[Message]) -> Value {
        let mut body = json!({"model": self.model, "messages": messages_json(messages), "temperature": 0});
        if let Some(effort) = &self.reasoning_effort {
            body["reasoning_effort"] = json!(effort);
        }
        body
    }

    /// Get the text and the numbers from the JSON answer.
    pub fn parse_response(json: &Value) -> Result<Reply> {
        if let Some(error) = error_message(json) {
            return Err(Error::new(format!("LLM API error: {error}")));
        }
        let message = &json["choices"][0]["message"];
        let content = message["content"]
            .as_str()
            .ok_or_else(|| Error::new("The answer of the LLM API has no message."))?;
        let (text, tag_thinking) = split_thinking(content);
        // Some servers send the thinking text in a separate field.
        let field_thinking = message["reasoning_content"]
            .as_str()
            .or(message["reasoning"].as_str())
            .map(|t| t.trim().chars().count());
        let usage = Usage {
            prompt_tokens: json["usage"]["prompt_tokens"].as_u64(),
            output_tokens: json["usage"]["completion_tokens"].as_u64(),
            thinking_chars: tag_thinking + field_thinking.unwrap_or(0),
            ..Usage::default()
        };
        Ok(Reply { text, usage })
    }
}

#[async_trait]
impl Llm for OpenAiCompatible {
    async fn chat(&self, messages: &[Message]) -> Result<Reply> {
        let url = format!("{}/chat/completions", self.base_url);
        let mut request = self.http.post(&url).json(&self.request_body(messages));
        if let Some(key) = &self.api_key {
            request = request.bearer_auth(key);
        }
        let response = request
            .send()
            .await
            .map_err(|e| Error::new(format!("Cannot connect to the LLM API at {}. ({e})", self.base_url)))?;
        let json = read_json(response).await?;
        Self::parse_response(&json)
    }

    fn name(&self) -> String {
        format!("{} / {}", self.label, self.model)
    }
}

// ----- Anthropic -----

/// A client for the Anthropic Messages API (Claude models).
pub struct Anthropic {
    http: reqwest::Client,
    base_url: String,
    model: String,
    api_key: Option<String>,
}

/// The maximum number of output tokens for one answer.
/// Current Claude models think before they answer, and the thinking tokens count in this limit.
/// Thus the limit must be larger than the longest answer. We pay only for the tokens that the model writes.
pub const ANTHROPIC_MAX_TOKENS: u32 = 8192;

impl Anthropic {
    /// `base_url` is the part before `/v1/messages`, for example `https://api.anthropic.com`.
    pub fn new(base_url: &str, model: &str, api_key: Option<String>) -> Self {
        Anthropic {
            http: http_client(),
            base_url: base_url.trim_end_matches('/').to_string(),
            model: model.to_string(),
            api_key,
        }
    }

    /// The JSON body for `/v1/messages`.
    /// The API takes the system text in a separate field.
    /// We mark the system text for the prompt cache. The facts are in it, and they do not change often.
    pub fn request_body(&self, messages: &[Message]) -> Value {
        let system: Vec<&str> = messages
            .iter()
            .filter(|m| m.role == Role::System)
            .map(|m| m.content.as_str())
            .collect();
        let chat: Vec<&Message> = messages.iter().filter(|m| m.role != Role::System).collect();
        let mut body = json!({
            "model": self.model,
            "max_tokens": ANTHROPIC_MAX_TOKENS,
            "messages": chat.iter().map(|m| json!({"role": m.role.as_str(), "content": m.content})).collect::<Vec<_>>(),
        });
        if !system.is_empty() {
            body["system"] = json!([{
                "type": "text",
                "text": system.join("\n\n"),
                "cache_control": {"type": "ephemeral"}
            }]);
        }
        body
    }

    /// Get the text and the numbers from the JSON answer.
    pub fn parse_response(json: &Value) -> Result<Reply> {
        if json["type"] == "error" || json["error"].is_object() {
            let message = json["error"]["message"].as_str().unwrap_or("unknown error");
            return Err(Error::new(format!("Anthropic API error: {message}")));
        }
        // Check why the model stopped before we use the text.
        match json["stop_reason"].as_str() {
            Some("refusal") => {
                let category = json["stop_details"]["category"].as_str().unwrap_or("no category");
                return Err(Error::new(format!(
                    "Claude did not answer this request (refusal: {category}). Write the question in another way."
                )));
            }
            Some("max_tokens") => {
                return Err(Error::new(format!(
                    "The answer of Claude stopped at the limit of {ANTHROPIC_MAX_TOKENS} output tokens. The answer is not complete."
                )));
            }
            _ => {}
        }
        let blocks = json["content"]
            .as_array()
            .ok_or_else(|| Error::new("The answer of the Anthropic API has no content."))?;
        let block_text = |kind: &str, field: &str| -> String {
            blocks
                .iter()
                .filter(|b| b["type"] == kind)
                .filter_map(|b| b[field].as_str())
                .collect::<Vec<_>>()
                .join("")
        };
        let text = block_text("text", "text");
        let thinking = block_text("thinking", "thinking");
        let u = &json["usage"];
        // The prompt has three parts: new tokens, tokens read from the cache, tokens written to the cache.
        let prompt = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"]
            .iter()
            .filter_map(|k| u[*k].as_u64())
            .reduce(|a, b| a + b);
        let usage = Usage {
            prompt_tokens: prompt,
            output_tokens: u["output_tokens"].as_u64(),
            thinking_chars: thinking.trim().chars().count(),
            ..Usage::default()
        };
        Ok(Reply {
            text: text.trim().to_string(),
            usage,
        })
    }
}

#[async_trait]
impl Llm for Anthropic {
    async fn chat(&self, messages: &[Message]) -> Result<Reply> {
        let url = format!("{}/v1/messages", self.base_url);
        let mut request = self
            .http
            .post(&url)
            .header("anthropic-version", "2023-06-01")
            .json(&self.request_body(messages));
        if let Some(key) = &self.api_key {
            request = request.header("x-api-key", key);
        }
        let response = request.send().await.map_err(|e| {
            Error::new(format!(
                "Cannot connect to the Anthropic API at {}. ({e})",
                self.base_url
            ))
        })?;
        let json = read_json(response).await?;
        Self::parse_response(&json)
    }

    fn name(&self) -> String {
        format!("anthropic / {}", self.model)
    }
}

// ----- Settings -----

/// The type of LLM server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    /// A local Ollama server.
    Ollama,
    /// OpenAI, or any server with the OpenAI `/chat/completions` API.
    OpenAi,
    /// Google Gemini, through its OpenAI-compatible endpoint.
    Gemini,
    /// Anthropic Claude, through the Messages API.
    Anthropic,
}

impl Provider {
    /// The default address, the default model and the extra variable for the API key.
    fn defaults(self) -> (&'static str, &'static str, &'static [&'static str]) {
        match self {
            Provider::Ollama => ("http://localhost:11434", "llama3.2", &[]),
            Provider::OpenAi => ("https://api.openai.com/v1", "gpt-4o-mini", &["OPENAI_API_KEY"]),
            Provider::Gemini => (
                "https://generativelanguage.googleapis.com/v1beta/openai",
                "gemini-flash-latest",
                &["GEMINI_API_KEY", "GOOGLE_API_KEY"],
            ),
            Provider::Anthropic => ("https://api.anthropic.com", "claude-haiku-5-5", &["ANTHROPIC_API_KEY"]),
        }
    }

    /// The value for `LLM_PROVIDER`.
    pub fn key(self) -> &'static str {
        match self {
            Provider::Ollama => "ollama",
            Provider::OpenAi => "openai",
            Provider::Gemini => "gemini",
            Provider::Anthropic => "anthropic",
        }
    }

    /// `true` if the data goes to a service on the Internet.
    pub fn is_cloud(self) -> bool {
        self != Provider::Ollama
    }
}

/// The settings of the LLM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmConfig {
    pub provider: Provider,
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    /// The name of the variable that gave the key, for example `GEMINI_API_KEY`.
    pub api_key_var: Option<String>,
    /// `Some(false)` asks the model not to think. Only for Ollama.
    pub think: Option<bool>,
    /// How long Ollama keeps the model in memory. Only for Ollama.
    pub keep_alive: String,
    /// The reasoning effort. Only for OpenAI and Gemini.
    pub reasoning_effort: Option<String>,
}

impl LlmConfig {
    /// Read the settings with a lookup function, for example `std::env::var`.
    ///
    /// | Variable       | Default                                              |
    /// |----------------|------------------------------------------------------|
    /// | `LLM_PROVIDER` | `ollama`, `openai`, `gemini` or `anthropic`          |
    /// | `LLM_BASE_URL` | the address of the provider                          |
    /// | `LLM_MODEL`    | a small model of the provider                        |
    /// | `LLM_API_KEY`  | `OPENAI_API_KEY`, `GEMINI_API_KEY` or `ANTHROPIC_API_KEY` |
    /// | `LLM_THINK`    | the default of the model (`off` stops thinking)      |
    /// | `LLM_KEEP_ALIVE` | `30m`                                              |
    /// | `LLM_REASONING_EFFORT` | no value (OpenAI and Gemini only)            |
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let get = |key: &str| get(key).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let provider = match get("LLM_PROVIDER").as_deref().map(str::to_lowercase).as_deref() {
            None | Some("ollama") => Provider::Ollama,
            Some("openai") | Some("openai-compatible") => Provider::OpenAi,
            Some("gemini") | Some("google") => Provider::Gemini,
            Some("anthropic") | Some("claude") => Provider::Anthropic,
            Some(other) => {
                return Err(Error::new(format!(
                    "Unknown LLM_PROVIDER '{other}'. Use 'ollama', 'openai', 'gemini' or 'anthropic'."
                )));
            }
        };
        let (url, model, key_names) = provider.defaults();
        let base_url = get("LLM_BASE_URL").unwrap_or_else(|| url.to_string());
        let (api_key_var, api_key) = std::iter::once("LLM_API_KEY")
            .chain(key_names.iter().copied())
            .find_map(|k| get(k).map(|v| (k.to_string(), v)))
            .unzip();
        // A cloud API needs a key. A local OpenAI-compatible server (LM Studio, vLLM) does not.
        let local = base_url.contains("localhost") || base_url.contains("127.0.0.1");
        if api_key.is_none() && provider.is_cloud() && !local {
            let names: Vec<&str> = std::iter::once("LLM_API_KEY")
                .chain(key_names.iter().copied())
                .collect();
            return Err(Error::new(format!(
                "The provider '{}' needs an API key. Set one of these variables: {}.",
                provider.key(),
                names.join(", ")
            )));
        }
        Ok(LlmConfig {
            provider,
            base_url,
            model: get("LLM_MODEL").unwrap_or_else(|| model.to_string()),
            api_key,
            api_key_var,
            think: match get("LLM_THINK").as_deref().map(str::to_lowercase).as_deref() {
                None => None,
                Some("off" | "false" | "0" | "no") => Some(false),
                Some(_) => Some(true),
            },
            keep_alive: get("LLM_KEEP_ALIVE").unwrap_or_else(|| "30m".to_string()),
            reasoning_effort: get("LLM_REASONING_EFFORT").map(|e| e.to_lowercase()),
        })
    }

    /// A short identifier of the model, for example `ollama:llama3.2:3b`.
    pub fn key(&self) -> String {
        format!("{}:{}", self.provider.key(), self.model)
    }

    /// `true` if the questions and the class facts go to the Internet.
    pub fn is_cloud(&self) -> bool {
        let local = self.base_url.contains("localhost") || self.base_url.contains("127.0.0.1");
        self.provider.is_cloud() && !local
    }

    /// A warning for the console if the class data goes to the Internet.
    pub fn privacy_note(&self) -> Option<String> {
        let local = self.base_url.contains("localhost") || self.base_url.contains("127.0.0.1");
        (self.provider.is_cloud() && !local).then(|| {
            format!(
                "Note: the LLM is a cloud API ({}). The questions and the class facts (first names and birth places) go to it.",
                self.base_url
            )
        })
    }

    /// Make the LLM client for these settings.
    pub fn build(&self) -> Arc<dyn Llm> {
        match self.provider {
            Provider::Ollama => {
                Arc::new(Ollama::new(&self.base_url, &self.model).with_options(&self.keep_alive, self.think))
            }
            Provider::OpenAi | Provider::Gemini => Arc::new(
                OpenAiCompatible::new(&self.base_url, &self.model, self.api_key.clone())
                    .with_options(self.provider.key(), self.reasoning_effort.clone()),
            ),
            Provider::Anthropic => Arc::new(Anthropic::new(&self.base_url, &self.model, self.api_key.clone())),
        }
    }
}

/// One model of the list `LLM_MODELS`: its settings, or the reason why we cannot use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSpec {
    /// For example `anthropic:claude-haiku-4-5`.
    pub key: String,
    pub config: std::result::Result<LlmConfig, String>,
}

/// All the models of the app: first the main model (the `LLM_*` variables),
/// then the models in `LLM_MODELS`. Each entry is `provider:model`, for example
/// `LLM_MODELS="ollama:qwen2.5:7b, anthropic:claude-haiku-4-5"`.
///
/// For the other models, the keys come from `OPENAI_API_KEY`, `GEMINI_API_KEY` or `ANTHROPIC_API_KEY`.
/// `LLM_BASE_URL` and `LLM_API_KEY` are only for the models of the main provider.
/// A model with an error (for example, no key) stays in the list with the reason.
pub fn model_specs(main: &LlmConfig, get: impl Fn(&str) -> Option<String>) -> Vec<ModelSpec> {
    let mut specs = vec![ModelSpec {
        key: main.key(),
        config: Ok(main.clone()),
    }];
    let list = get("LLM_MODELS").unwrap_or_default();
    for entry in list.split([',', '\n']).map(str::trim).filter(|e| !e.is_empty()) {
        let spec = match entry.split_once(':') {
            Some((provider, model)) if !model.trim().is_empty() => {
                let (provider, model) = (provider.trim().to_lowercase(), model.trim().to_string());
                let same_provider = provider == main.provider.key();
                let config = LlmConfig::from_lookup(|key| match key {
                    "LLM_PROVIDER" => Some(provider.clone()),
                    "LLM_MODEL" => Some(model.clone()),
                    "LLM_BASE_URL" | "LLM_API_KEY" if !same_provider => None,
                    other => get(other),
                })
                .map_err(|e| e.0);
                let key = match &config {
                    Ok(c) => c.key(),
                    Err(_) => format!("{provider}:{model}"),
                };
                ModelSpec { key, config }
            }
            _ => ModelSpec {
                key: entry.to_string(),
                config: Err(format!(
                    "Write the model as provider:model, for example ollama:llama3.2. Not '{entry}'."
                )),
            },
        };
        if !specs.iter().any(|s| s.key == spec.key) {
            specs.push(spec);
        }
    }
    specs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn llm_models_adds_more_models() {
        let get = lookup(&[
            ("LLM_MODEL", "llama3.2:3b"),
            ("LLM_BASE_URL", "http://gpu:11434"),
            (
                "LLM_MODELS",
                "ollama:qwen2.5:7b, anthropic:claude-haiku-4-5,ollama:llama3.2:3b, openai:gpt-x, nomodel",
            ),
            ("ANTHROPIC_API_KEY", "a-key"),
        ]);
        let main = LlmConfig::from_lookup(&get).unwrap();
        let specs = model_specs(&main, &get);
        let keys: Vec<&str> = specs.iter().map(|s| s.key.as_str()).collect();
        // The main model is first. A model is not two times in the list.
        assert_eq!(
            keys,
            [
                "ollama:llama3.2:3b",
                "ollama:qwen2.5:7b",
                "anthropic:claude-haiku-4-5",
                "openai:gpt-x",
                "nomodel"
            ]
        );
        // The same provider uses LLM_BASE_URL. The model name can have ':'.
        let qwen = specs[1].config.as_ref().unwrap();
        assert_eq!(
            (qwen.base_url.as_str(), qwen.model.as_str()),
            ("http://gpu:11434", "qwen2.5:7b")
        );
        let claude = specs[2].config.as_ref().unwrap();
        assert_eq!(claude.base_url, "https://api.anthropic.com");
        assert!(claude.is_cloud() && !qwen.is_cloud());
        // No key, and a wrong entry: errors, not a crash.
        assert!(specs[3].config.as_ref().unwrap_err().contains("OPENAI_API_KEY"));
        assert!(specs[4].config.as_ref().unwrap_err().contains("provider:model"));
    }

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn the_default_is_a_local_ollama() {
        let config = LlmConfig::from_lookup(lookup(&[])).unwrap();
        assert_eq!(config.provider, Provider::Ollama);
        assert_eq!(config.base_url, "http://localhost:11434");
        assert_eq!(config.model, "llama3.2");
        assert_eq!(config.api_key, None);
        assert_eq!(config.build().name(), "ollama / llama3.2");
    }

    #[test]
    fn we_can_change_to_an_openai_compatible_api() {
        let config = LlmConfig::from_lookup(lookup(&[
            ("LLM_PROVIDER", "OpenAI"),
            ("LLM_MODEL", "my-model"),
            ("LLM_API_KEY", "secret"),
        ]))
        .unwrap();
        assert_eq!(config.provider, Provider::OpenAi);
        assert_eq!(config.base_url, "https://api.openai.com/v1");
        assert_eq!(config.model, "my-model");
        assert_eq!(config.api_key.as_deref(), Some("secret"));
    }

    #[test]
    fn gemini_uses_its_openai_endpoint_and_its_own_key_name() {
        let config =
            LlmConfig::from_lookup(lookup(&[("LLM_PROVIDER", "gemini"), ("GEMINI_API_KEY", "g-key")])).unwrap();
        assert_eq!(config.provider, Provider::Gemini);
        assert_eq!(
            config.base_url,
            "https://generativelanguage.googleapis.com/v1beta/openai"
        );
        assert_eq!(config.model, "gemini-flash-latest");
        assert_eq!(config.api_key.as_deref(), Some("g-key"));
        assert_eq!(config.build().name(), "gemini / gemini-flash-latest");
        assert!(config.privacy_note().unwrap().contains("class facts"));
    }

    #[test]
    fn anthropic_has_its_own_client() {
        let config = LlmConfig::from_lookup(lookup(&[
            ("LLM_PROVIDER", "anthropic"),
            ("ANTHROPIC_API_KEY", "a-key"),
            // LLM_API_KEY wins over the provider variable.
            ("LLM_API_KEY", "main-key"),
        ]))
        .unwrap();
        assert_eq!(config.base_url, "https://api.anthropic.com");
        assert_eq!(config.api_key.as_deref(), Some("main-key"));
        assert_eq!(config.build().name(), "anthropic / claude-haiku-5-5");
    }

    #[test]
    fn a_cloud_api_with_no_key_is_an_error() {
        let error = LlmConfig::from_lookup(lookup(&[("LLM_PROVIDER", "anthropic")])).unwrap_err();
        assert!(error.0.contains("ANTHROPIC_API_KEY"), "{error}");
        assert!(LlmConfig::from_lookup(lookup(&[("LLM_PROVIDER", "openai")])).is_err());
        // A local OpenAI-compatible server needs no key, and the data stays here.
        let local = LlmConfig::from_lookup(lookup(&[
            ("LLM_PROVIDER", "openai"),
            ("LLM_BASE_URL", "http://localhost:1234/v1"),
        ]))
        .unwrap();
        assert_eq!(local.privacy_note(), None);
        assert_eq!(LlmConfig::from_lookup(lookup(&[])).unwrap().privacy_note(), None);
    }

    #[test]
    fn the_reasoning_effort_goes_to_openai_compatible_apis() {
        let llm = OpenAiCompatible::new("http://x/v1", "m", None).with_options("gemini", Some("low".into()));
        assert_eq!(llm.request_body(&[Message::user("q")])["reasoning_effort"], "low");
        let plain = OpenAiCompatible::new("http://x/v1", "m", None);
        assert!(
            plain
                .request_body(&[Message::user("q")])
                .get("reasoning_effort")
                .is_none()
        );
    }

    #[test]
    fn the_anthropic_body_has_the_system_text_apart_and_cached() {
        let body = Anthropic::new("http://x/", "claude", None).request_body(&[
            Message::system("facts"),
            Message::user("q"),
            Message::assistant("a"),
            Message::user("q2"),
        ]);
        assert_eq!(body["model"], "claude");
        assert_eq!(body["max_tokens"], 8192);
        assert_eq!(body["system"][0]["text"], "facts");
        assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(body["messages"].as_array().unwrap().len(), 3);
        assert_eq!(body["messages"][0]["role"], "user");
        assert_eq!(body["messages"][1]["role"], "assistant");
    }

    #[test]
    fn a_cut_answer_or_a_refusal_is_an_error() {
        let cut = json!({
            "stop_reason": "max_tokens",
            "content": [{"type": "text", "text": "SELECT ?x WHERE {"}],
            "usage": {"input_tokens": 10, "output_tokens": 8192}
        });
        let e = Anthropic::parse_response(&cut).unwrap_err().0;
        assert!(e.contains("limit of 8192 output tokens"), "{e}");
        let refusal = json!({
            "stop_reason": "refusal",
            "stop_details": {"type": "refusal", "category": "cyber"},
            "content": [],
            "usage": {"input_tokens": 10, "output_tokens": 0}
        });
        let e = Anthropic::parse_response(&refusal).unwrap_err().0;
        assert!(e.contains("refusal: cyber"), "{e}");
        let ok = json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": "Hi"}], "usage": {}});
        assert_eq!(Anthropic::parse_response(&ok).unwrap().text, "Hi");
    }

    #[test]
    fn we_read_the_anthropic_answer() {
        let json = json!({
            "content": [{"type": "thinking", "thinking": "hmm"}, {"type": "text", "text": " Hola "}],
            "usage": {"input_tokens": 10, "cache_read_input_tokens": 900, "output_tokens": 5}
        });
        let reply = Anthropic::parse_response(&json).unwrap();
        assert_eq!(reply.text, "Hola");
        assert_eq!(reply.usage.prompt_tokens, Some(910));
        assert_eq!(reply.usage.output_tokens, Some(5));
        assert_eq!(reply.usage.thinking_chars, 3);
        let error = json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}});
        assert!(
            Anthropic::parse_response(&error)
                .unwrap_err()
                .0
                .contains("invalid x-api-key")
        );
    }

    #[test]
    fn we_find_the_error_message_in_all_forms() {
        assert_eq!(
            error_message(&json!({"error": "no model"})).as_deref(),
            Some("no model")
        );
        assert_eq!(
            error_message(&json!({"error": {"message": "bad key", "type": "authentication_error"}})).as_deref(),
            Some("bad key (authentication_error)")
        );
        // Gemini sends a list.
        let gemini = json!([{"error": {"code": 400, "message": "API key not valid.", "status": "INVALID_ARGUMENT"}}]);
        assert_eq!(
            error_message(&gemini).as_deref(),
            Some("API key not valid. (INVALID_ARGUMENT)")
        );
        assert!(
            OpenAiCompatible::parse_response(&gemini)
                .unwrap_err()
                .0
                .contains("API key not valid")
        );
        assert_eq!(error_message(&json!({"choices": []})), None);
    }

    #[test]
    fn we_remember_which_variable_gave_the_key() {
        let config = LlmConfig::from_lookup(lookup(&[("LLM_PROVIDER", "gemini"), ("GOOGLE_API_KEY", "k")])).unwrap();
        assert_eq!(config.api_key_var.as_deref(), Some("GOOGLE_API_KEY"));
        assert_eq!(LlmConfig::from_lookup(lookup(&[])).unwrap().api_key_var, None);
    }

    #[test]
    fn an_unknown_provider_is_an_error() {
        assert!(LlmConfig::from_lookup(lookup(&[("LLM_PROVIDER", "magic")])).is_err());
    }

    #[test]
    fn the_ollama_body_has_the_messages_and_no_stream() {
        let body = Ollama::new("http://x/", "m").request_body(&[Message::system("s"), Message::user("q")]);
        assert_eq!(body["model"], "m");
        assert_eq!(body["stream"], false);
        assert_eq!(body["messages"][0]["role"], "system");
        assert_eq!(body["messages"][1]["content"], "q");
    }

    #[test]
    fn we_read_the_ollama_answer() {
        let ok = json!({"message": {"role": "assistant", "content": "Hello"}});
        assert_eq!(Ollama::parse_response(&ok).unwrap().text, "Hello");
        let bad = json!({"error": "model not found"});
        assert!(Ollama::parse_response(&bad).unwrap_err().0.contains("model not found"));
    }

    #[test]
    fn we_read_the_openai_answer() {
        let ok = json!({"choices": [{"message": {"role": "assistant", "content": "Hola"}}]});
        assert_eq!(OpenAiCompatible::parse_response(&ok).unwrap().text, "Hola");
        let bad = json!({"error": {"message": "invalid key"}});
        assert!(
            OpenAiCompatible::parse_response(&bad)
                .unwrap_err()
                .0
                .contains("invalid key")
        );
    }

    #[test]
    fn the_openai_body_has_the_model() {
        let body = OpenAiCompatible::new("http://x/v1/", "gpt", None).request_body(&[Message::user("q")]);
        assert_eq!(body["model"], "gpt");
        assert_eq!(body["messages"][0]["role"], "user");
    }

    #[test]
    fn we_read_the_ollama_numbers() {
        let json = json!({
            "message": {"content": "SELECT", "thinking": "Let me think."},
            "prompt_eval_count": 900, "eval_count": 50,
            "load_duration": 2_000_000_000u64, "prompt_eval_duration": 300_000_000u64, "eval_duration": 1_000_000_000u64
        });
        let usage = Ollama::parse_response(&json).unwrap().usage;
        assert_eq!(usage.prompt_tokens, Some(900));
        assert_eq!(usage.output_tokens, Some(50));
        assert_eq!(usage.load_ms, Some(2000));
        assert_eq!(usage.thinking_chars, 13);
        assert_eq!(
            usage.summary(),
            "load 2.00 s · prompt 900 tokens in 0.30 s · output 50 tokens in 1.00 s (50 tokens/s) · thinking 13 characters"
        );
    }

    #[test]
    fn we_read_the_openai_numbers() {
        let json = json!({
            "choices": [{"message": {"content": "<think>hmm</think>Hola"}}],
            "usage": {"prompt_tokens": 10, "completion_tokens": 3}
        });
        let reply = OpenAiCompatible::parse_response(&json).unwrap();
        assert_eq!(reply.text, "Hola");
        assert_eq!(
            reply.usage.summary(),
            "prompt 10 tokens · output 3 tokens · thinking 3 characters"
        );
    }

    #[test]
    fn we_remove_the_thinking_text() {
        assert_eq!(split_thinking("<think>a b</think>\nAnswer"), ("Answer".to_string(), 3));
        assert_eq!(split_thinking("No thinking"), ("No thinking".to_string(), 0));
        assert_eq!(split_thinking("A <think>never closed"), ("A".to_string(), 12));
    }

    #[test]
    fn a_warm_up_writes_only_one_token() {
        let body = Ollama::new("http://x", "m").warm_up_body(&[Message::user("q")]);
        assert_eq!(body["options"]["num_predict"], 1);
        assert_eq!(body["options"]["temperature"], 0);
    }

    #[test]
    fn the_ollama_body_has_keep_alive_and_think() {
        let plain = Ollama::new("http://x", "m").request_body(&[]);
        assert_eq!(plain["keep_alive"], "30m");
        assert!(plain.get("think").is_none());
        let no_think = Ollama::new("http://x", "m")
            .with_options("1h", Some(false))
            .request_body(&[]);
        assert_eq!(no_think["think"], false);
        assert_eq!(no_think["keep_alive"], "1h");
    }

    #[test]
    fn llm_think_off_stops_thinking() {
        let config = LlmConfig::from_lookup(lookup(&[("LLM_THINK", "off"), ("LLM_KEEP_ALIVE", "2h")])).unwrap();
        assert_eq!(config.think, Some(false));
        assert_eq!(config.keep_alive, "2h");
        assert_eq!(LlmConfig::from_lookup(lookup(&[])).unwrap().think, None);
    }
}
