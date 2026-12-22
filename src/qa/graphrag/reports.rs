//! The reports of the communities: a title and a short summary that the LLM writes.
//!
//! The key of a report is the text of the facts of its community. If the facts of a
//! community change, the community gets a new report. The other reports stay.
//! The reports are also in a file next to the data file. Thus a new start of the
//! server needs no new LLM calls.

use crate::error::{Error, Result};
use crate::llm::{Llm, Message};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// The instructions for a community report.
pub const REPORT_PROMPT: &str = r#"You write a short report about one community of a Knowledge Graph about a class: people, their families, their birth places and their courses.
Use only the facts that you get. Do not invent facts. Write in English.
Use this format:
TITLE: a short title, for example "The family of Ana and Paco"
SUMMARY: 3 to 5 sentences. Name all the people. Tell the family relations, the birth places, the occupations and the courses."#;

/// The report of one community.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub title: String,
    pub summary: String,
}

impl Report {
    /// The report as text for a prompt.
    pub fn text(&self) -> String {
        format!("{}: {}", self.title, self.summary)
    }
}

/// Read the reply of the LLM. If there is no `TITLE:` line, the title is `fallback`.
pub fn parse_report(reply: &str, fallback: &str) -> Report {
    let mut title = None;
    let mut summary = Vec::new();
    for line in reply.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let clean = line.trim_start_matches(['*', '#', ' ']);
        if let Some(t) = clean.strip_prefix("TITLE:") {
            title = Some(t.trim_matches(['"', '*', ' ']).to_string());
        } else if let Some(s) = clean.strip_prefix("SUMMARY:") {
            summary.push(s.trim().to_string());
        } else {
            summary.push(clean.to_string());
        }
    }
    Report {
        title: title.filter(|t| !t.is_empty()).unwrap_or_else(|| fallback.to_string()),
        summary: summary.join(" "),
    }
}

/// The reports, with the facts of their community as the key.
pub struct ReportStore {
    reports: Mutex<HashMap<String, Report>>,
    file: Option<PathBuf>,
    /// Only one update at the same time.
    updating: tokio::sync::Mutex<()>,
}

impl ReportStore {
    /// A store. If `file` has reports, the store uses them.
    pub fn new(file: Option<PathBuf>) -> Self {
        let reports = file
            .as_ref()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .and_then(|text| serde_json::from_str::<Vec<(String, Report)>>(&text).ok())
            .map(|list| list.into_iter().collect())
            .unwrap_or_default();
        ReportStore {
            reports: Mutex::new(reports),
            file,
            updating: tokio::sync::Mutex::new(()),
        }
    }

    /// The report for each community. `communities` has the facts and a fallback title of each community.
    /// The LLM writes the missing reports. Remove the reports of old communities.
    /// Return the reports, in the order of the communities, and the number of new reports.
    pub async fn update(&self, communities: &[(String, String)], llm: &dyn Llm) -> Result<(Vec<Report>, usize)> {
        let _one = self.updating.lock().await;
        let mut new = 0;
        for (facts, fallback) in communities {
            if self.reports.lock().unwrap().contains_key(facts) {
                continue;
            }
            let reply = llm
                .chat(&[Message::system(REPORT_PROMPT), Message::user(format!("FACTS\n{facts}"))])
                .await?;
            let report = parse_report(&reply.text, fallback);
            self.reports.lock().unwrap().insert(facts.clone(), report);
            new += 1;
        }
        let removed = {
            let mut reports = self.reports.lock().unwrap();
            let before = reports.len();
            reports.retain(|facts, _| communities.iter().any(|(f, _)| f == facts));
            before != reports.len()
        };
        if new > 0 || removed {
            self.save()?;
        }
        let reports = self.reports.lock().unwrap();
        let list = communities.iter().map(|(f, _)| reports[f].clone()).collect();
        Ok((list, new))
    }

    pub fn len(&self) -> usize {
        self.reports.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn save(&self) -> Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        let mut list: Vec<(String, Report)> = self
            .reports
            .lock()
            .unwrap()
            .iter()
            .map(|(f, r)| (f.clone(), r.clone()))
            .collect();
        list.sort_by(|a, b| a.0.cmp(&b.0));
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Error::new(e.to_string()))?;
        }
        let text = serde_json::to_string_pretty(&list).map_err(|e| Error::new(e.to_string()))?;
        std::fs::write(file, text).map_err(|e| Error::new(format!("Cannot write {}: {e}", file.display())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::FakeLlm;

    #[test]
    fn we_read_the_title_and_the_summary() {
        let r = parse_report(
            "**TITLE:** \"The family of Ana\"\nSUMMARY: Ana lives here.\nShe has a father.",
            "x",
        );
        assert_eq!(r.title, "The family of Ana");
        assert_eq!(r.summary, "Ana lives here. She has a father.");
        assert_eq!(parse_report("Only text.", "Ana, Paco").title, "Ana, Paco");
    }

    #[tokio::test]
    async fn only_new_communities_get_a_new_report_and_the_file_keeps_them() {
        let dir = std::env::temp_dir().join(format!("kg-reports-{}", std::process::id()));
        let file = dir.join("communities.json");
        let _ = std::fs::remove_file(&file);
        let store = ReportStore::new(Some(file.clone()));
        let llm = FakeLlm::new(&[
            "TITLE: A\nSUMMARY: about a",
            "TITLE: B\nSUMMARY: about b",
            "TITLE: C\nSUMMARY: c",
        ]);
        let a = ("facts a".to_string(), "fa".to_string());
        let b = ("facts b".to_string(), "fb".to_string());
        let (list, new) = store.update(&[a.clone(), b.clone()], llm.as_ref()).await.unwrap();
        assert_eq!((list[0].title.as_str(), list[1].title.as_str(), new), ("A", "B", 2));
        // The same communities need no LLM call.
        let (_, new) = store.update(&[a.clone(), b.clone()], llm.as_ref()).await.unwrap();
        assert_eq!(new, 0);
        // A changed community gets a new report. The old report goes away.
        let c = ("facts c".to_string(), "fc".to_string());
        let (list, new) = store.update(&[a.clone(), c], llm.as_ref()).await.unwrap();
        assert_eq!((list[1].title.as_str(), new, store.len()), ("C", 1, 2));
        // A new store reads the file.
        let again = ReportStore::new(Some(file.clone()));
        assert_eq!(again.len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
