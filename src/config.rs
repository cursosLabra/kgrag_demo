//! The settings of the application.
//! All settings come from environment variables. All have a default.

use crate::embed::EmbedConfig;
use crate::error::Result;
use crate::llm::{LlmConfig, ModelSpec, model_specs};
use std::path::PathBuf;

/// The settings of the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    /// `KG_PORT`. The default is 3000.
    pub port: u16,
    /// `KG_DATA_FILE`. The Turtle file for the graph. The default is `data/graph.ttl`.
    pub data_file: PathBuf,
    /// `WIKIDATA`. Set it to `off` if there is no Internet connection.
    pub wikidata: bool,
    /// `LLM_WARMUP`. Load the model when the server starts. Set it to `off` to stop this.
    pub warm_up: bool,
    /// The LLM settings. See `LlmConfig::from_lookup`.
    pub llm: LlmConfig,
    /// All the models: the main model, then `LLM_MODELS`. See `model_specs`.
    pub models: Vec<ModelSpec>,
    /// The embedding settings for the RAG method. See `EmbedConfig::from_lookup`.
    pub embed: EmbedConfig,
    /// `ROUTER_FAST` and `ROUTER_STRONG`: the keys of the fast and the strong model of the router.
    /// `None` uses the default. See `ModelList::set_roles`.
    pub router_fast: Option<String>,
    pub router_strong: Option<String>,
}

impl Config {
    /// The file of the vector index: next to the data file. Thus it is also in `data/`.
    pub fn index_file(&self) -> PathBuf {
        self.data_file.with_file_name("vectors.json")
    }

    /// The file of the community reports of the GraphRAG method. It is also in `data/`.
    pub fn communities_file(&self) -> PathBuf {
        self.data_file.with_file_name("communities.json")
    }
}

impl Config {
    /// Read the settings from the environment variables.
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Read the settings with a lookup function. Tests use this function.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let port = get("KG_PORT").and_then(|p| p.trim().parse().ok()).unwrap_or(3000);
        let data_file = get("KG_DATA_FILE").unwrap_or_else(|| "data/graph.ttl".into()).into();
        let off = |key: &str| matches!(get(key).as_deref().map(str::trim), Some("off" | "false" | "0"));
        let wikidata = !off("WIKIDATA");
        let warm_up = !off("LLM_WARMUP");
        let llm = LlmConfig::from_lookup(&get)?;
        let models = model_specs(&llm, &get);
        Ok(Config {
            port,
            data_file,
            wikidata,
            warm_up,
            llm,
            models,
            embed: EmbedConfig::from_lookup(&get)?,
            router_fast: get("ROUTER_FAST").filter(|v| !v.trim().is_empty()),
            router_strong: get("ROUTER_STRONG").filter(|v| !v.trim().is_empty()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_simple() {
        let config = Config::from_lookup(|_| None).unwrap();
        assert_eq!(config.port, 3000);
        assert_eq!(config.data_file, PathBuf::from("data/graph.ttl"));
        assert!(config.wikidata);
        assert!(config.warm_up);
        assert_eq!(config.index_file(), PathBuf::from("data/vectors.json"));
        assert_eq!(config.communities_file(), PathBuf::from("data/communities.json"));
    }

    #[test]
    fn we_can_change_the_settings() {
        let config = Config::from_lookup(|key| match key {
            "KG_PORT" => Some("8080".into()),
            "KG_DATA_FILE" => Some("/tmp/x.ttl".into()),
            "WIKIDATA" => Some("off".into()),
            "LLM_WARMUP" => Some("off".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(config.port, 8080);
        assert_eq!(config.data_file, PathBuf::from("/tmp/x.ttl"));
        assert!(!config.wikidata);
        assert!(!config.warm_up);
    }
}
