//! A small demo that combines a Knowledge Graph with LLMs.
//!
//! - `graph`: the family Knowledge Graph in Oxigraph.
//! - `relation`: the family relations (father, aunt, ...).
//! - `wikidata`: places and the link to Wikidata.
//! - `llm`: the connection to the LLM (Ollama or an OpenAI-compatible API).
//! - `chat`: the chat engine that joins the graph, Wikidata and the LLM.
//! - `web`: the web pages.

pub mod chat;
pub mod checks;
pub mod config;
pub mod debug;
pub mod embed;
pub mod error;
pub mod fakes;
pub mod graph;
pub mod graph_qa;
pub mod grounding;
pub mod i18n;
pub mod llm;
pub mod owl;
pub mod rag;
pub mod relation;
pub mod roster;
pub mod rules;
pub mod sparql_log;
pub mod viz;
pub mod web;
pub mod wikidata;
pub mod wikidata_qa;
