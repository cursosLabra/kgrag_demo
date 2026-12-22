//! A log of the SPARQL queries that the system runs.
//!
//! The SPARQL page shows the log. Thus you can see the queries of the chat
//! and of the Wikidata steps, and run them again in the editor.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

/// The number of queries that the log keeps.
pub const LOG_SIZE: usize = 30;

/// Where a query runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Target {
    /// The class graph: the stored facts and the inferred triples.
    #[default]
    Graph,
    /// The class graph: only the stored (declared) facts.
    Declared,
    /// The Wikidata Query Service.
    Wikidata,
}

impl Target {
    pub fn all() -> [Target; 3] {
        [Target::Graph, Target::Declared, Target::Wikidata]
    }

    /// The value in URLs and forms.
    pub fn key(self) -> &'static str {
        match self {
            Target::Graph => "graph",
            Target::Declared => "declared",
            Target::Wikidata => "wikidata",
        }
    }

    pub fn from_key(key: &str) -> Target {
        Target::all().into_iter().find(|t| t.key() == key).unwrap_or_default()
    }

    /// The English name. The web pages translate it.
    pub fn label(self) -> &'static str {
        match self {
            Target::Graph => "Class graph (declared and inferred)",
            Target::Declared => "Class graph (only declared)",
            Target::Wikidata => "Wikidata Query Service",
        }
    }
}

/// One query that the system ran.
#[derive(Debug, Clone, PartialEq)]
pub struct LoggedQuery {
    /// Which part of the system ran the query, in English. The web pages translate it.
    pub source: &'static str,
    pub target: Target,
    pub query: String,
    pub ms: u64,
    /// The number of results, or the error.
    pub outcome: Result<usize, String>,
}

/// The log. It is cheap to clone. All clones use the same list.
#[derive(Debug, Clone, Default)]
pub struct QueryLog(Arc<Mutex<VecDeque<LoggedQuery>>>);

impl QueryLog {
    /// Add a query. The log keeps only the last `LOG_SIZE` queries.
    pub fn record(&self, entry: LoggedQuery) {
        let mut list = self.0.lock().expect("the log lock must work");
        if list.len() == LOG_SIZE {
            list.pop_back();
        }
        list.push_front(entry);
    }

    /// The queries, the newest first.
    pub fn recent(&self) -> Vec<LoggedQuery> {
        self.0.lock().expect("the log lock must work").iter().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(n: usize) -> LoggedQuery {
        LoggedQuery {
            source: "test",
            target: Target::Graph,
            query: format!("ASK {{ }} # {n}"),
            ms: 1,
            outcome: Ok(n),
        }
    }

    #[test]
    fn the_log_keeps_the_newest_queries() {
        let log = QueryLog::default();
        for n in 0..LOG_SIZE + 5 {
            log.record(entry(n));
        }
        let recent = log.recent();
        assert_eq!(recent.len(), LOG_SIZE);
        assert_eq!(recent[0].outcome, Ok(LOG_SIZE + 4));
        assert_eq!(recent.last().unwrap().outcome, Ok(5));
    }

    #[test]
    fn a_target_key_goes_both_ways() {
        for target in Target::all() {
            assert_eq!(Target::from_key(target.key()), target);
        }
        assert_eq!(Target::from_key("other"), Target::Graph);
    }
}
