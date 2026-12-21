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
        let json: Value = response.json().await?;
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
        }
    }

    /// The JSON body for the `/chat/completions` endpoint.
    pub fn request_body(&self, messages: &[Message]) -> Value {
        json!({"model": self.model, "messages": messages_json(messages), "temperature": 0})
    }

    /// Get the text and the numbers from the JSON answer.
    pub fn parse_response(json: &Value) -> Result<Reply> {
        if let Some(error) = json["error"]["message"].as_str().or(json["error"].as_str()) {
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
        let json: Value = response.json().await?;
        Self::parse_response(&json)
    }

    fn name(&self) -> String {
        format!("openai-compatible / {}", self.model)
    }
}

// ----- Settings -----

/// The type of LLM server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Ollama,
    OpenAi,
}

/// The settings of the LLM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LlmConfig {
    pub provider: Provider,
    pub base_url: String,
    pub model: String,
    pub api_key: Option<String>,
    /// `Some(false)` asks the model not to think. Only for Ollama.
    pub think: Option<bool>,
    /// How long Ollama keeps the model in memory. Only for Ollama.
    pub keep_alive: String,
}

impl LlmConfig {
    /// Read the settings with a lookup function, for example `std::env::var`.
    ///
    /// | Variable       | Default                                              |
    /// |----------------|------------------------------------------------------|
    /// | `LLM_PROVIDER` | `ollama` (the other value is `openai`)               |
    /// | `LLM_BASE_URL` | `http://localhost:11434` or `https://api.openai.com/v1` |
    /// | `LLM_MODEL`    | `llama3.2` or `gpt-4o-mini`                          |
    /// | `LLM_API_KEY`  | no key                                               |
    /// | `LLM_THINK`    | the default of the model (`off` stops thinking)      |
    /// | `LLM_KEEP_ALIVE` | `30m`                                              |
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let get = |key: &str| get(key).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let provider = match get("LLM_PROVIDER").as_deref().map(str::to_lowercase).as_deref() {
            None | Some("ollama") => Provider::Ollama,
            Some("openai") | Some("openai-compatible") => Provider::OpenAi,
            Some(other) => {
                return Err(Error::new(format!(
                    "Unknown LLM_PROVIDER '{other}'. Use 'ollama' or 'openai'."
                )));
            }
        };
        let (url, model) = match provider {
            Provider::Ollama => ("http://localhost:11434", "llama3.2"),
            Provider::OpenAi => ("https://api.openai.com/v1", "gpt-4o-mini"),
        };
        Ok(LlmConfig {
            provider,
            base_url: get("LLM_BASE_URL").unwrap_or_else(|| url.to_string()),
            model: get("LLM_MODEL").unwrap_or_else(|| model.to_string()),
            api_key: get("LLM_API_KEY"),
            think: match get("LLM_THINK").as_deref().map(str::to_lowercase).as_deref() {
                None => None,
                Some("off" | "false" | "0" | "no") => Some(false),
                Some(_) => Some(true),
            },
            keep_alive: get("LLM_KEEP_ALIVE").unwrap_or_else(|| "30m".to_string()),
        })
    }

    /// Make the LLM client for these settings.
    pub fn build(&self) -> Arc<dyn Llm> {
        match self.provider {
            Provider::Ollama => {
                Arc::new(Ollama::new(&self.base_url, &self.model).with_options(&self.keep_alive, self.think))
            }
            Provider::OpenAi => Arc::new(OpenAiCompatible::new(&self.base_url, &self.model, self.api_key.clone())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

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
