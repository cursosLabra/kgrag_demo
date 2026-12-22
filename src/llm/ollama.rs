//! The client for a local Ollama server.

use super::*;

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
