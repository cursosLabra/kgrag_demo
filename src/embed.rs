//! Embeddings: a text becomes a vector of numbers.
//! Texts with a similar meaning get vectors that are near. The RAG method uses them.
//!
//! - `OllamaEmbedder` uses an embedding model of Ollama (default: `nomic-embed-text`).
//!   The class data stays on this computer.
//! - `WordEmbedder` needs no model. It counts the words of the text.
//!   Tests use it. It also works with no Ollama, but it does not know synonyms.

use crate::error::{Error, Result};
use crate::graph::normalize;
use crate::llm::read_json;
use async_trait::async_trait;
use serde_json::json;
use std::time::Duration;

/// Makes vectors from texts.
#[async_trait]
pub trait Embedder: Send + Sync {
    /// One vector for each text. `query` is true for a question, false for a document.
    async fn embed(&self, texts: &[String], query: bool) -> Result<Vec<Vec<f32>>>;
    /// A name for people, for example `ollama / nomic-embed-text`.
    fn name(&self) -> String;
}

/// An embedding model of Ollama. It uses the API `/api/embed`.
pub struct OllamaEmbedder {
    base_url: String,
    model: String,
    client: reqwest::Client,
}

impl OllamaEmbedder {
    pub fn new(base_url: &str, model: &str) -> Self {
        OllamaEmbedder {
            base_url: base_url.trim_end_matches('/').to_string(),
            model: model.to_string(),
            client: reqwest::Client::builder()
                .timeout(Duration::from_secs(300))
                .build()
                .unwrap_or_default(),
        }
    }

    /// The body of the request. The nomic models need a prefix that tells the task.
    pub fn request_body(&self, texts: &[String], query: bool) -> serde_json::Value {
        let prefix = match (self.model.contains("nomic"), query) {
            (true, true) => "search_query: ",
            (true, false) => "search_document: ",
            (false, _) => "",
        };
        let input: Vec<String> = texts.iter().map(|t| format!("{prefix}{t}")).collect();
        json!({ "model": self.model, "input": input })
    }
}

/// Read the vectors from the answer of `/api/embed`.
pub fn parse_embeddings(json: &serde_json::Value) -> Result<Vec<Vec<f32>>> {
    let list = json["embeddings"]
        .as_array()
        .ok_or_else(|| Error::new("The answer of Ollama has no embeddings."))?;
    Ok(list
        .iter()
        .map(|v| {
            v.as_array()
                .map(|n| n.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect())
                .unwrap_or_default()
        })
        .collect())
}

#[async_trait]
impl Embedder for OllamaEmbedder {
    async fn embed(&self, texts: &[String], query: bool) -> Result<Vec<Vec<f32>>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let url = format!("{}/api/embed", self.base_url);
        let response = self
            .client
            .post(&url)
            .json(&self.request_body(texts, query))
            .send()
            .await
            .map_err(|e| {
                Error::new(format!(
                    "Cannot connect to Ollama at {} for embeddings. Is Ollama running? Did you run 'ollama pull {}'? ({e})",
                    self.base_url, self.model
                ))
            })?;
        let vectors = parse_embeddings(&read_json(response).await?)?;
        if vectors.len() != texts.len() {
            return Err(Error::new("Ollama gave a wrong number of embeddings."));
        }
        Ok(vectors)
    }

    fn name(&self) -> String {
        format!("ollama / {}", self.model)
    }
}

/// The size of the vectors of `WordEmbedder`.
const WORD_DIMENSIONS: usize = 512;

/// A simple embedder with no model: each word adds 1 to one place of the vector.
/// It finds texts with the same words. "Andalucía" and "Andalusia" are different words for it.
#[derive(Default)]
pub struct WordEmbedder;

impl WordEmbedder {
    pub fn vector(text: &str) -> Vec<f32> {
        let mut v = vec![0.0; WORD_DIMENSIONS];
        for word in normalize(text).split(' ').filter(|w| w.len() > 2) {
            // FNV-1a: a simple and stable hash.
            let mut hash: u32 = 2_166_136_261;
            for b in word.bytes() {
                hash = (hash ^ b as u32).wrapping_mul(16_777_619);
            }
            v[hash as usize % WORD_DIMENSIONS] += 1.0;
        }
        v
    }
}

#[async_trait]
impl Embedder for WordEmbedder {
    async fn embed(&self, texts: &[String], _query: bool) -> Result<Vec<Vec<f32>>> {
        Ok(texts.iter().map(|t| Self::vector(t)).collect())
    }

    fn name(&self) -> String {
        "words (no model)".into()
    }
}

/// The settings of the embeddings, from environment variables.
///
/// | Variable         | Default                                     |
/// |------------------|---------------------------------------------|
/// | `EMBED_PROVIDER` | `ollama` (or `words`: no model)             |
/// | `EMBED_MODEL`    | `nomic-embed-text`                          |
/// | `EMBED_URL`      | `http://localhost:11434`                    |
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbedConfig {
    pub provider: String,
    pub model: String,
    pub url: String,
}

impl EmbedConfig {
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let get = |key: &str| get(key).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let provider = get("EMBED_PROVIDER").unwrap_or_else(|| "ollama".into()).to_lowercase();
        if provider != "ollama" && provider != "words" {
            return Err(Error::new(format!(
                "Unknown EMBED_PROVIDER '{provider}'. Use 'ollama' or 'words'."
            )));
        }
        Ok(EmbedConfig {
            provider,
            model: get("EMBED_MODEL").unwrap_or_else(|| "nomic-embed-text".into()),
            url: get("EMBED_URL").unwrap_or_else(|| "http://localhost:11434".into()),
        })
    }

    pub fn build(&self) -> std::sync::Arc<dyn Embedder> {
        if self.provider == "words" {
            std::sync::Arc::new(WordEmbedder)
        } else {
            std::sync::Arc::new(OllamaEmbedder::new(&self.url, &self.model))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nomic_model_gets_the_task_prefix() {
        let e = OllamaEmbedder::new("http://localhost:11434/", "nomic-embed-text");
        let body = e.request_body(&["Ana".into()], true);
        assert_eq!(body["input"][0], "search_query: Ana");
        let body = e.request_body(&["Ana".into()], false);
        assert_eq!(body["input"][0], "search_document: Ana");
        let other = OllamaEmbedder::new("http://x", "bge-m3");
        assert_eq!(other.request_body(&["Ana".into()], true)["input"][0], "Ana");
    }

    #[test]
    fn we_read_the_vectors_of_ollama() {
        let json = json!({"model": "m", "embeddings": [[0.1, 0.2], [0.3, 0.4]]});
        let v = parse_embeddings(&json).unwrap();
        assert_eq!(v.len(), 2);
        assert!((v[1][0] - 0.3).abs() < 1e-6);
        assert!(parse_embeddings(&json!({"error": "x"})).is_err());
    }

    #[test]
    fn the_word_embedder_ignores_accents_and_case() {
        assert_eq!(WordEmbedder::vector("Andalucía"), WordEmbedder::vector("andalucia"));
        assert_ne!(WordEmbedder::vector("Andalucía"), WordEmbedder::vector("Andalusia"));
    }

    #[test]
    fn the_settings_have_defaults() {
        let c = EmbedConfig::from_lookup(|_| None).unwrap();
        assert_eq!(c.model, "nomic-embed-text");
        assert_eq!(c.build().name(), "ollama / nomic-embed-text");
        let c = EmbedConfig::from_lookup(|k| (k == "EMBED_PROVIDER").then(|| "words".into())).unwrap();
        assert_eq!(c.build().name(), "words (no model)");
        assert!(EmbedConfig::from_lookup(|k| (k == "EMBED_PROVIDER").then(|| "x".into())).is_err());
    }
}
