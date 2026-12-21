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

/// A Large Language Model that can continue a conversation.
#[async_trait]
pub trait Llm: Send + Sync {
    /// Send the messages. Get the text of the next message.
    async fn chat(&self, messages: &[Message]) -> Result<String>;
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
}

impl Ollama {
    pub fn new(base_url: &str, model: &str) -> Self {
        Ollama {
            http: http_client(),
            base_url: base_url.trim_end_matches('/').to_string(),
            model: model.to_string(),
        }
    }

    /// The JSON body for the `/api/chat` endpoint.
    pub fn request_body(&self, messages: &[Message]) -> Value {
        json!({
            "model": self.model,
            "messages": messages_json(messages),
            "stream": false,
            "options": {"temperature": 0}
        })
    }

    /// Get the text from the JSON answer of Ollama.
    pub fn parse_response(json: &Value) -> Result<String> {
        if let Some(error) = json["error"].as_str() {
            return Err(Error::new(format!("Ollama error: {error}")));
        }
        json["message"]["content"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| Error::new("The answer of Ollama has no message."))
    }
}

#[async_trait]
impl Llm for Ollama {
    async fn chat(&self, messages: &[Message]) -> Result<String> {
        let url = format!("{}/api/chat", self.base_url);
        let response = self
            .http
            .post(&url)
            .json(&self.request_body(messages))
            .send()
            .await
            .map_err(|e| {
                Error::new(format!(
                    "Cannot connect to Ollama at {}. Is Ollama running? ({e})",
                    self.base_url
                ))
            })?;
        let json: Value = response.json().await?;
        Self::parse_response(&json)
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

    /// Get the text from the JSON answer.
    pub fn parse_response(json: &Value) -> Result<String> {
        if let Some(error) = json["error"]["message"].as_str().or(json["error"].as_str()) {
            return Err(Error::new(format!("LLM API error: {error}")));
        }
        json["choices"][0]["message"]["content"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| Error::new("The answer of the LLM API has no message."))
    }
}

#[async_trait]
impl Llm for OpenAiCompatible {
    async fn chat(&self, messages: &[Message]) -> Result<String> {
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
        })
    }

    /// Make the LLM client for these settings.
    pub fn build(&self) -> Arc<dyn Llm> {
        match self.provider {
            Provider::Ollama => Arc::new(Ollama::new(&self.base_url, &self.model)),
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
        assert_eq!(Ollama::parse_response(&ok).unwrap(), "Hello");
        let bad = json!({"error": "model not found"});
        assert!(Ollama::parse_response(&bad).unwrap_err().0.contains("model not found"));
    }

    #[test]
    fn we_read_the_openai_answer() {
        let ok = json!({"choices": [{"message": {"role": "assistant", "content": "Hola"}}]});
        assert_eq!(OpenAiCompatible::parse_response(&ok).unwrap(), "Hola");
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
}
