//! A debug tool for the LLM settings.
//!
//! The debug page sends one request to the configured LLM API and shows:
//! - the request: method, address, headers and body,
//! - the same request as a `curl` command and as a Nushell command,
//! - the response: HTTP status, time and body,
//! - the text that the application reads from the response.
//!
//! The API key never goes to the page. We show only where it comes from and its length.
//! The page cannot change the address of the API. It uses only the server settings.

use crate::llm::{Anthropic, LlmConfig, Message, Ollama, OpenAiCompatible, Provider, error_message};
use serde_json::Value;
use std::time::{Duration, Instant};

/// The text that replaces the API key on the page.
pub const HIDDEN: &str = "[hidden]";

/// The maximum number of characters of a response body on the page.
const MAX_BODY_CHARS: usize = 20_000;

/// What the debug page can send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Send a short question to the chat endpoint.
    Chat,
    /// Ask the API for the list of models.
    Models,
}

/// One HTTP request to the LLM API. The headers have `[hidden]` in place of the key.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiCall {
    pub method: &'static str,
    pub url: String,
    /// The headers, with the key hidden.
    pub headers: Vec<(String, String)>,
    /// The JSON body. `None` for a GET request.
    pub body: Option<Value>,
}

/// The answer of the LLM API.
#[derive(Debug, Clone, PartialEq)]
pub struct ApiResult {
    /// The HTTP status, for example `200 OK`. `None` if there was no connection.
    pub status: Option<String>,
    pub ms: u64,
    pub content_type: Option<String>,
    /// The body. JSON is pretty-printed. The key is hidden.
    pub body: String,
    /// The text that the application reads, or the error.
    pub outcome: Result<String, String>,
}

/// Facts about the API key. They do not show the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInfo {
    /// The variable that gave the key, for example `GEMINI_API_KEY`.
    pub variable: Option<String>,
    pub chars: usize,
    /// Problems that we can see, for example quotes in the key.
    pub warnings: Vec<&'static str>,
}

/// Look at the key, but do not show it.
pub fn key_info(config: &LlmConfig) -> KeyInfo {
    let key = config.api_key.as_deref().unwrap_or("");
    let mut warnings = Vec::new();
    if config.api_key.is_none() && config.provider.is_cloud() {
        warnings.push("There is no API key.");
    }
    if key.contains(['"', '\'']) {
        warnings.push("The key has quotes. Remove them.");
    }
    if key.chars().any(char::is_whitespace) {
        warnings.push("The key has spaces or line breaks. Remove them.");
    }
    if key.starts_with("$") || key.starts_with("($") {
        warnings.push("The key starts with $. The shell did not replace the variable.");
    }
    let expected = match config.provider {
        Provider::Gemini => Some(("AIza", "A Google API key usually starts with AIza.")),
        Provider::Anthropic => Some(("sk-ant-", "An Anthropic key usually starts with sk-ant-.")),
        Provider::OpenAi if config.base_url.contains("api.openai.com") => {
            Some(("sk-", "An OpenAI key usually starts with sk-."))
        }
        _ => None,
    };
    if let Some((prefix, warning)) = expected
        && config.api_key.is_some()
        && !key.starts_with(prefix)
    {
        warnings.push(warning);
    }
    KeyInfo {
        variable: config.api_key_var.clone(),
        chars: key.chars().count(),
        warnings,
    }
}

/// The address of the chat endpoint.
pub fn chat_url(config: &LlmConfig) -> String {
    let base = config.base_url.trim_end_matches('/');
    match config.provider {
        Provider::Ollama => format!("{base}/api/chat"),
        Provider::OpenAi | Provider::Gemini => format!("{base}/chat/completions"),
        Provider::Anthropic => format!("{base}/v1/messages"),
    }
}

/// The headers for the API. `key` is the real key or `[hidden]`.
fn headers(config: &LlmConfig, key: Option<&str>, with_body: bool) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    if with_body {
        headers.push(("Content-Type".to_string(), "application/json".to_string()));
    }
    if let Some(key) = key {
        match config.provider {
            Provider::Anthropic => headers.push(("x-api-key".to_string(), key.to_string())),
            _ => headers.push(("Authorization".to_string(), format!("Bearer {key}"))),
        }
    }
    if config.provider == Provider::Anthropic {
        headers.push(("anthropic-version".to_string(), "2023-06-01".to_string()));
    }
    headers
}

/// The request for an action. It is the same request that the chat sends.
pub fn api_call(config: &LlmConfig, action: Action, question: &str) -> ApiCall {
    let hidden = config.api_key.as_ref().map(|_| HIDDEN);
    let base = config.base_url.trim_end_matches('/');
    match action {
        Action::Chat => {
            let messages = [Message::user(question)];
            let body = match config.provider {
                Provider::Ollama => Ollama::new(base, &config.model)
                    .with_options(&config.keep_alive, config.think)
                    .request_body(&messages),
                Provider::OpenAi | Provider::Gemini => OpenAiCompatible::new(base, &config.model, None)
                    .with_options(config.provider.key(), config.reasoning_effort.clone())
                    .request_body(&messages),
                Provider::Anthropic => Anthropic::new(base, &config.model, None).request_body(&messages),
            };
            ApiCall {
                method: "POST",
                url: chat_url(config),
                headers: headers(config, hidden, true),
                body: Some(body),
            }
        }
        Action::Models => ApiCall {
            method: "GET",
            url: match config.provider {
                Provider::Ollama => format!("{base}/api/tags"),
                Provider::OpenAi | Provider::Gemini => format!("{base}/models"),
                Provider::Anthropic => format!("{base}/v1/models"),
            },
            headers: headers(config, hidden, false),
            body: None,
        },
    }
}

/// The name of the variable for the key in the commands.
fn key_variable(config: &LlmConfig) -> String {
    config.api_key_var.clone().unwrap_or_else(|| match config.provider {
        Provider::Gemini => "GEMINI_API_KEY".into(),
        Provider::Anthropic => "ANTHROPIC_API_KEY".into(),
        _ => "OPENAI_API_KEY".into(),
    })
}

/// The request as a `curl` command for Bash. The key comes from the environment variable.
pub fn curl_command(config: &LlmConfig, call: &ApiCall) -> String {
    let var = key_variable(config);
    let mut lines = vec![format!("curl -sS -X {} '{}'", call.method, call.url)];
    for (name, value) in &call.headers {
        let value = value.replace(HIDDEN, &format!("${var}"));
        lines.push(format!("  -H \"{name}: {value}\""));
    }
    if let Some(body) = &call.body {
        let json = serde_json::to_string(body).unwrap_or_default().replace('\'', "'\\''");
        lines.push(format!("  -d '{json}'"));
    }
    lines.join(" \\\n")
}

/// The request as a Nushell command. The key comes from `$env`.
pub fn nushell_command(config: &LlmConfig, call: &ApiCall) -> String {
    let var = key_variable(config);
    let headers: Vec<String> = call
        .headers
        .iter()
        .filter(|(name, _)| name != "Content-Type")
        .map(|(name, value)| {
            if value.contains(HIDDEN) {
                let value = value.replace(HIDDEN, &format!("($env.{var})"));
                format!("{name} $\"{value}\"")
            } else {
                format!("{name} \"{value}\"")
            }
        })
        .collect();
    let headers = if headers.is_empty() {
        String::new()
    } else {
        format!(" --headers [{}]", headers.join(" "))
    };
    match &call.body {
        None => format!("http get --full --allow-errors{headers} '{}'", call.url),
        Some(body) => format!(
            "http post --full --allow-errors --content-type application/json{headers} '{}' '{}'",
            call.url,
            serde_json::to_string(body).unwrap_or_default().replace('\'', "\\'")
        ),
    }
}

/// Replace the key in a text, if it is there.
fn hide_key(config: &LlmConfig, text: &str) -> String {
    match config.api_key.as_deref() {
        Some(key) if key.len() >= 4 => text.replace(key, HIDDEN),
        _ => text.to_string(),
    }
}

/// Read the useful part of an answer: the text of the chat, or the names of the models.
fn outcome(config: &LlmConfig, action: Action, ok: bool, json: Option<&Value>) -> Result<String, String> {
    let Some(json) = json else {
        return Err("The answer is not JSON.".to_string());
    };
    if let Some(message) = error_message(json) {
        return Err(message);
    }
    if !ok {
        return Err("The API answered with an error status.".to_string());
    }
    match action {
        Action::Chat => {
            let reply = match config.provider {
                Provider::Ollama => Ollama::parse_response(json),
                Provider::OpenAi | Provider::Gemini => OpenAiCompatible::parse_response(json),
                Provider::Anthropic => Anthropic::parse_response(json),
            };
            reply.map(|r| r.text).map_err(|e| e.0)
        }
        Action::Models => {
            let list = json["data"].as_array().or(json["models"].as_array());
            let names: Vec<String> = list
                .into_iter()
                .flatten()
                .filter_map(|m| m["id"].as_str().or(m["name"].as_str()))
                .map(|n| n.trim_start_matches("models/").to_string())
                .collect();
            if names.is_empty() {
                Err("The answer has no list of models.".to_string())
            } else {
                Ok(names.join("\n"))
            }
        }
    }
}

/// Send the request with the real key and read the answer.
pub async fn send(config: &LlmConfig, action: Action, call: &ApiCall) -> ApiResult {
    let started = Instant::now();
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(120))
        .build()
        .expect("the HTTP client must start");
    let mut request = match call.method {
        "GET" => http.get(&call.url),
        _ => http.post(&call.url),
    };
    for (name, value) in headers(config, config.api_key.as_deref(), call.body.is_some()) {
        request = request.header(name, value);
    }
    if let Some(body) = &call.body {
        request = request.json(body);
    }
    let response = match request.send().await {
        Ok(r) => r,
        Err(e) => {
            return ApiResult {
                status: None,
                ms: started.elapsed().as_millis() as u64,
                content_type: None,
                body: String::new(),
                outcome: Err(hide_key(config, &format!("Cannot connect: {e}"))),
            };
        }
    };
    let status = response.status();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(String::from);
    let text = response.text().await.unwrap_or_default();
    let json: Option<Value> = serde_json::from_str(&text).ok();
    let mut body = match &json {
        Some(j) => serde_json::to_string_pretty(j).unwrap_or(text.clone()),
        None => text.clone(),
    };
    if let Some((cut, _)) = body.char_indices().nth(MAX_BODY_CHARS) {
        body.truncate(cut);
        body += "\n...";
    }
    ApiResult {
        status: Some(status.to_string()),
        ms: started.elapsed().as_millis() as u64,
        content_type,
        body: hide_key(config, &body),
        outcome: outcome(config, action, status.is_success(), json.as_ref()).map_err(|e| hide_key(config, &e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn config(pairs: &[(&str, &str)]) -> LlmConfig {
        let map: HashMap<&str, &str> = pairs.iter().copied().collect();
        LlmConfig::from_lookup(|k| map.get(k).map(|v| v.to_string())).unwrap()
    }

    fn gemini() -> LlmConfig {
        config(&[("LLM_PROVIDER", "gemini"), ("GEMINI_API_KEY", "AIzaSECRET123")])
    }

    #[test]
    fn the_request_hides_the_key() {
        let call = api_call(&gemini(), Action::Chat, "Hello");
        assert_eq!(
            call.url,
            "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions"
        );
        assert!(
            call.headers
                .contains(&("Authorization".into(), "Bearer [hidden]".into()))
        );
        assert_eq!(call.body.as_ref().unwrap()["model"], "gemini-flash-latest");
        assert_eq!(call.body.as_ref().unwrap()["messages"][0]["content"], "Hello");
        assert!(!format!("{call:?}").contains("SECRET"));
    }

    #[test]
    fn the_commands_use_the_variable_not_the_key() {
        let config = gemini();
        let call = api_call(&config, Action::Chat, "It's me");
        let curl = curl_command(&config, &call);
        assert!(curl.contains(r#"-H "Authorization: Bearer $GEMINI_API_KEY""#), "{curl}");
        assert!(curl.contains("'\\''"), "{curl}");
        assert!(!curl.contains("SECRET"));
        let nu = nushell_command(&config, &call);
        assert!(
            nu.contains(r#"--headers [Authorization $"Bearer ($env.GEMINI_API_KEY)"]"#),
            "{nu}"
        );
        assert!(nu.starts_with("http post --full --allow-errors"));
        let models = api_call(&config, Action::Models, "");
        assert_eq!(
            models.url,
            "https://generativelanguage.googleapis.com/v1beta/openai/models"
        );
        assert!(nushell_command(&config, &models).starts_with("http get"));
    }

    #[test]
    fn anthropic_uses_its_own_headers() {
        let config = config(&[("LLM_PROVIDER", "anthropic"), ("ANTHROPIC_API_KEY", "sk-ant-x")]);
        let call = api_call(&config, Action::Models, "");
        assert_eq!(call.url, "https://api.anthropic.com/v1/models");
        assert!(call.headers.contains(&("x-api-key".into(), HIDDEN.into())));
        assert!(
            call.headers
                .contains(&("anthropic-version".into(), "2023-06-01".into()))
        );
    }

    #[test]
    fn we_see_problems_in_the_key_without_showing_it() {
        let info = key_info(&gemini());
        assert_eq!(info.variable.as_deref(), Some("GEMINI_API_KEY"));
        assert_eq!(info.chars, 13);
        assert!(info.warnings.is_empty());
        let quoted = config(&[("LLM_PROVIDER", "gemini"), ("GEMINI_API_KEY", "\"AIzaX\"")]);
        let warnings = key_info(&quoted).warnings;
        assert!(warnings.contains(&"The key has quotes. Remove them."));
        assert!(warnings.contains(&"A Google API key usually starts with AIza."));
        let unreplaced = config(&[("LLM_PROVIDER", "gemini"), ("GEMINI_API_KEY", "$GEMINI_KEY")]);
        assert!(
            key_info(&unreplaced)
                .warnings
                .iter()
                .any(|w| w.contains("did not replace"))
        );
    }

    #[test]
    fn we_read_the_list_of_models() {
        let config = gemini();
        let openai_form = serde_json::json!({"data": [{"id": "models/gemini-flash-latest"}, {"id": "gemini-x"}]});
        assert_eq!(
            outcome(&config, Action::Models, true, Some(&openai_form)).unwrap(),
            "gemini-flash-latest\ngemini-x"
        );
        let ollama_form = serde_json::json!({"models": [{"name": "llama3.2:latest"}]});
        assert_eq!(
            outcome(&config, Action::Models, true, Some(&ollama_form)).unwrap(),
            "llama3.2:latest"
        );
        let error = serde_json::json!([{"error": {"message": "API key not valid.", "status": "INVALID_ARGUMENT"}}]);
        assert_eq!(
            outcome(&config, Action::Chat, false, Some(&error)).unwrap_err(),
            "API key not valid. (INVALID_ARGUMENT)"
        );
    }

    #[test]
    fn all_the_key_warnings_have_a_spanish_text() {
        use crate::i18n::{Lang, tr};
        let warnings = [
            key_info(&config(&[
                ("LLM_PROVIDER", "gemini"),
                ("LLM_BASE_URL", "http://localhost:1"),
            ]))
            .warnings,
            key_info(&config(&[("LLM_PROVIDER", "gemini"), ("GEMINI_API_KEY", "$X \"y\"")])).warnings,
            key_info(&config(&[("LLM_PROVIDER", "anthropic"), ("ANTHROPIC_API_KEY", "x")])).warnings,
            key_info(&config(&[("LLM_PROVIDER", "openai"), ("OPENAI_API_KEY", "x")])).warnings,
        ]
        .concat();
        assert_eq!(warnings.len(), 7, "{warnings:?}");
        for w in warnings {
            assert_ne!(tr(Lang::Es, w), w, "no Spanish text for: {w}");
        }
    }
}
