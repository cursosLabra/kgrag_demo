//! The list of the LLM models that the app can use.
//!
//! The first model is the main model and the default. The other models come from `LLM_MODELS`.
//! A model with an error (for example, no API key) stays in the list with the reason,
//! so that the pages can show it as "not available".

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
        ModelList { models }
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
        ModelList { models }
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
    fn fake_llms_use_their_names_as_keys() {
        let list = ModelList::from_llms(vec![(FakeLlm::new(&[]), false), (FakeLlm::named("other", &[]), true)]);
        assert_eq!(list.main().key, "fake");
        assert!(list.get("other").unwrap().cloud);
    }
}
