//! The client for the Anthropic Messages API (Claude models).

use super::*;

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
