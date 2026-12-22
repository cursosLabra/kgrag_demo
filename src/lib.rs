//! A small demo that combines a Knowledge Graph with LLMs.
//!
//! The code has five layers. A layer uses only the layers below it.
//! See `docs/ARCHITECTURE.md`.
//!
//! 1. Base: `rdf`, `error`, `i18n`.
//! 2. Knowledge Graph: `graph`, `relation`, `rules`, `owl`, `sparql_log`, `roster`, `viz`.
//! 3. Outside services: `llm`, `wikidata`, `embed`, `regions`.
//! 4. Question answering: `qa`.
//! 5. Web: `web`.
//!
//! `config` reads the settings. `fakes` has fake services for the tests.

pub mod config;
pub mod embed;
pub mod error;
pub mod fakes;
pub mod graph;
pub mod i18n;
pub mod llm;
pub mod owl;
pub mod qa;
pub mod rdf;
pub mod regions;
pub mod relation;
pub mod roster;
pub mod rules;
pub mod sparql_log;
pub mod viz;
pub mod web;
pub mod wikidata;
