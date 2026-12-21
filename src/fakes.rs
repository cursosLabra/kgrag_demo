//! Fake services for tests.
//! They do not use the network. Thus the tests are fast and stable.

use crate::error::{Error, Result};
use crate::llm::{Llm, Message, Reply};
use crate::wikidata::{Candidate, Place, PlaceService, WD_ENTITY};
use async_trait::async_trait;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A fake LLM. It gives the replies in order and keeps the messages it got.
pub struct FakeLlm {
    replies: Mutex<VecDeque<String>>,
    seen: Mutex<Vec<Vec<Message>>>,
}

impl FakeLlm {
    pub fn new(replies: &[&str]) -> Arc<Self> {
        Arc::new(FakeLlm {
            replies: Mutex::new(replies.iter().map(|r| r.to_string()).collect()),
            seen: Mutex::new(Vec::new()),
        })
    }

    /// All the calls, with the messages of each call.
    pub fn calls(&self) -> Vec<Vec<Message>> {
        self.seen.lock().unwrap().clone()
    }
}

#[async_trait]
impl Llm for FakeLlm {
    async fn chat(&self, messages: &[Message]) -> Result<Reply> {
        self.seen.lock().unwrap().push(messages.to_vec());
        self.replies
            .lock()
            .unwrap()
            .pop_front()
            .map(Reply::text)
            .ok_or_else(|| Error::new("The fake LLM has no more replies."))
    }

    fn name(&self) -> String {
        "fake".into()
    }
}

/// Spain, as Wikidata gives it.
pub fn spain() -> Place {
    Place {
        iri: format!("{WD_ENTITY}Q29"),
        label: "Spain".into(),
        label_es: Some("España".into()),
        ..Default::default()
    }
}

/// Madrid, as Wikidata gives it.
pub fn madrid() -> Place {
    Place {
        iri: format!("{WD_ENTITY}Q2807"),
        label: "Madrid".into(),
        label_es: Some("Madrid".into()),
        description: Some("capital of Spain".into()),
        population: Some(3_000_000),
        country: Some(Box::new(spain())),
    }
}

/// A fake Wikidata that knows only Madrid and Spain.
/// It counts the calls to `place`.
#[derive(Default)]
pub struct FakeWikidata {
    pub place_calls: AtomicUsize,
}

#[async_trait]
impl PlaceService for FakeWikidata {
    async fn search(&self, text: &str) -> Result<Vec<Candidate>> {
        if text.to_lowercase().contains("madrid") {
            Ok(vec![Candidate {
                qid: "Q2807".into(),
                label: "Madrid".into(),
                description: "capital of Spain".into(),
            }])
        } else {
            Ok(vec![])
        }
    }

    async fn place(&self, qid: &str) -> Result<Place> {
        self.place_calls.fetch_add(1, Ordering::SeqCst);
        match qid {
            "Q2807" => Ok(madrid()),
            "Q29" => Ok(spain()),
            _ => Err(Error::new(format!("The fake Wikidata does not know {qid}."))),
        }
    }
}
