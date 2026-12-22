//! The list of the LLM models that the app can use.
//!
//! The first model is the main model and the default. The other models come from `LLM_MODELS`.
//! A model with an error (for example, no API key) stays in the list with the reason,
//! so that the pages can show it as "not available".
//!
//! The router of the chat uses two roles: a fast model for simple questions and a strong
//! model for open or difficult questions. `ROUTER_FAST` and `ROUTER_STRONG` choose them.
//! The defaults: the first local model is fast. The first cloud model is strong. With no
//! cloud model, the largest local model (for example `qwen2.5:7b` before `llama3.2:3b`) is strong.

use super::{Llm, LlmConfig, ModelSpec};
use std::sync::Arc;

/// One LLM that the chat and the compare page can use.
#[derive(Clone)]
pub struct Model {
    /// For example `ollama:llama3.2:3b`. The forms send it.
    pub key: String,
    /// For example `ollama / llama3.2:3b`.
    pub name: String,
    /// The questions and the class facts go to the Internet.
    pub cloud: bool,
    /// The client. `None` if we cannot use the model.
    pub llm: Option<Arc<dyn Llm>>,
    /// Why we cannot use the model, for example no API key.
    pub error: Option<String>,
    /// The settings, for the debug page. Tests with fake LLMs have none.
    pub config: Option<LlmConfig>,
}

/// The models. The first model can always be used.
#[derive(Clone)]
pub struct ModelList {
    models: Vec<Model>,
    /// The index of the fast model and of the strong model, for the router.
    fast: usize,
    strong: usize,
}

/// The size of a model in billions of parameters, from its name: `qwen2.5:7b` gives 7.
pub fn model_size(name: &str) -> Option<f64> {
    name.split([':', '-', '_', ' ', '/'])
        .filter_map(|part| {
            part.to_lowercase()
                .strip_suffix('b')
                .and_then(|n| n.parse::<f64>().ok())
        })
        .next_back()
}

impl ModelList {
    /// Make the list from the settings. The first setting must be correct.
    pub fn from_specs(specs: &[ModelSpec]) -> Self {
        let models: Vec<Model> = specs
            .iter()
            .map(|spec| match &spec.config {
                Ok(config) => {
                    let llm = config.build();
                    Model {
                        key: spec.key.clone(),
                        name: llm.name(),
                        cloud: config.is_cloud(),
                        llm: Some(llm),
                        error: None,
                        config: Some(config.clone()),
                    }
                }
                Err(e) => Model {
                    key: spec.key.clone(),
                    name: spec.key.clone(),
                    cloud: false,
                    llm: None,
                    error: Some(e.clone()),
                    config: None,
                },
            })
            .collect();
        assert!(
            models.first().is_some_and(|m| m.llm.is_some()),
            "The main LLM settings must be correct."
        );
        ModelList::with_default_roles(models)
    }

    /// Make the list from LLM clients. Tests use it. The key of each model is its name.
    /// `bool` tells if the model is a cloud API.
    pub fn from_llms(llms: Vec<(Arc<dyn Llm>, bool)>) -> Self {
        assert!(!llms.is_empty(), "The app needs one LLM.");
        let models = llms
            .into_iter()
            .map(|(llm, cloud)| Model {
                key: llm.name(),
                name: llm.name(),
                cloud,
                llm: Some(llm),
                error: None,
                config: None,
            })
            .collect();
        ModelList::with_default_roles(models)
    }

    fn with_default_roles(models: Vec<Model>) -> Self {
        let usable = |m: &&Model| m.llm.is_some();
        let index = |key: &str| models.iter().position(|m| m.key == key).unwrap_or(0);
        let fast = models
            .iter()
            .filter(usable)
            .find(|m| !m.cloud)
            .map(|m| index(&m.key))
            .unwrap_or(0);
        let strong = models
            .iter()
            .filter(usable)
            .find(|m| m.cloud)
            .or_else(|| {
                models
                    .iter()
                    .filter(usable)
                    .filter(|m| !m.cloud && m.key != models[fast].key)
                    .filter_map(|m| model_size(&m.key).map(|size| (size, m)))
                    .filter(|(size, _)| model_size(&models[fast].key).is_none_or(|f| *size > f))
                    .max_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, m)| m)
            })
            .map(|m| index(&m.key))
            .unwrap_or(fast);
        ModelList { models, fast, strong }
    }

    /// Choose the fast and the strong model by their keys (`ROUTER_FAST`, `ROUTER_STRONG`).
    /// A key that is not in the list, or a model with an error, keeps the default.
    /// Return a warning for each key that we could not use.
    pub fn set_roles(&mut self, fast: Option<&str>, strong: Option<&str>) -> Vec<String> {
        let mut warnings = Vec::new();
        for (key, var, slot) in [(fast, "ROUTER_FAST", 0), (strong, "ROUTER_STRONG", 1)] {
            let Some(key) = key.map(str::trim).filter(|k| !k.is_empty()) else {
                continue;
            };
            match self.models.iter().position(|m| m.key == key && m.llm.is_some()) {
                Some(i) if slot == 0 => self.fast = i,
                Some(i) => self.strong = i,
                None => warnings.push(format!(
                    "{var}={key} is not a model that the app can use. The router uses the default."
                )),
            }
        }
        warnings
    }

    /// The model for simple questions.
    pub fn fast(&self) -> &Model {
        &self.models[self.fast]
    }

    /// The model for open or difficult questions.
    pub fn strong(&self) -> &Model {
        &self.models[self.strong]
    }

    /// The main model.
    pub fn main(&self) -> &Model {
        &self.models[0]
    }

    /// The client of the main model.
    pub fn main_llm(&self) -> Arc<dyn Llm> {
        self.main().llm.clone().expect("The main model has a client.")
    }

    /// The model with this key.
    pub fn get(&self, key: &str) -> Option<&Model> {
        self.models.iter().find(|m| m.key == key)
    }

    /// The client for a key. An unknown key, or a model with an error, gives the main model.
    pub fn llm(&self, key: &str) -> Arc<dyn Llm> {
        self.get(key)
            .and_then(|m| m.llm.clone())
            .unwrap_or_else(|| self.main_llm())
    }

    /// All the models, the main model first.
    pub fn iter(&self) -> impl Iterator<Item = &Model> {
        self.models.iter()
    }

    pub fn len(&self) -> usize {
        self.models.len()
    }

    pub fn is_empty(&self) -> bool {
        self.models.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::FakeLlm;
    use crate::llm::model_specs;

    #[test]
    fn an_unknown_or_broken_model_gives_the_main_model() {
        let get = |key: &str| (key == "LLM_MODELS").then(|| "openai:gpt-x, ollama:qwen2.5:7b".to_string());
        let main = LlmConfig::from_lookup(get).unwrap();
        let list = ModelList::from_specs(&model_specs(&main, get));
        assert_eq!(list.len(), 3);
        assert!(list.get("openai:gpt-x").unwrap().error.is_some());
        assert_eq!(list.llm("openai:gpt-x").name(), "ollama / llama3.2");
        assert_eq!(list.llm("nobody").name(), "ollama / llama3.2");
        assert_eq!(list.llm("ollama:qwen2.5:7b").name(), "ollama / qwen2.5:7b");
    }

    #[test]
    fn we_read_the_size_of_a_model_from_its_name() {
        assert_eq!(model_size("ollama:qwen2.5:7b"), Some(7.0));
        assert_eq!(model_size("ollama:phi3:3.8b"), Some(3.8));
        assert_eq!(model_size("ollama:llama3.2"), None);
        assert_eq!(model_size("gemini:gemini-flash-latest"), None);
    }

    #[test]
    fn the_router_roles_have_good_defaults_and_can_change() {
        let get = |key: &str| match key {
            "LLM_MODEL" => Some("llama3.2:3b".to_string()),
            "LLM_MODELS" => Some("ollama:qwen2.5:7b, ollama:qwen2.5:1.5b".to_string()),
            _ => None,
        };
        let main = LlmConfig::from_lookup(get).unwrap();
        let mut list = ModelList::from_specs(&model_specs(&main, get));
        // No cloud model: the largest local model is strong.
        assert_eq!(
            (list.fast().key.as_str(), list.strong().key.as_str()),
            ("ollama:llama3.2:3b", "ollama:qwen2.5:7b")
        );
        let warnings = list.set_roles(Some("ollama:qwen2.5:1.5b"), Some("nobody"));
        assert_eq!(list.fast().key, "ollama:qwen2.5:1.5b");
        assert_eq!(list.strong().key, "ollama:qwen2.5:7b");
        assert!(warnings[0].contains("ROUTER_STRONG=nobody"));
        // A cloud model is strong.
        let list = ModelList::from_llms(vec![(FakeLlm::new(&[]), false), (FakeLlm::named("other", &[]), true)]);
        assert_eq!(
            (list.fast().key.as_str(), list.strong().key.as_str()),
            ("fake", "other")
        );
    }

    #[test]
    fn fake_llms_use_their_names_as_keys() {
        let list = ModelList::from_llms(vec![(FakeLlm::new(&[]), false), (FakeLlm::named("other", &[]), true)]);
        assert_eq!(list.main().key, "fake");
        assert!(list.get("other").unwrap().cloud);
    }
}
