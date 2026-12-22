//! The client for any server with the OpenAI "chat completions" API.

use super::*;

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
