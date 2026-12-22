//! The LLM settings from the environment variables.

use super::*;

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
