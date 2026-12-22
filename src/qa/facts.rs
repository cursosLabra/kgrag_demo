//! The fast method: one LLM call with all the facts of the class graph as text.
//! It does not use SPARQL or Wikidata.

use super::{ANSWER_PROMPT, ChatEngine, MAX_HISTORY, Mode, Trace, Turn};
use crate::error::Result;
use crate::llm::Message;
use std::time::Instant;

/// In the fast mode, we send all the facts if the text is not too long.
pub const MAX_FACTS_MODE_CHARS: usize = 24_000;

impl ChatEngine {
    /// The fast mode: one LLM call with all the facts.
    /// The facts are in the system message, at the start of the prompt.
    /// Ollama keeps the start of the last prompt in a cache. Thus, for the next
    /// question, the LLM reads only the new part. This is much faster.
    pub(super) async fn ask_with_facts(&self, history: &[Turn], question: &str, facts: String) -> Result<Turn> {
        let started = Instant::now();
        let recent = &history[history.len().saturating_sub(MAX_HISTORY)..];
        let mut trace = Trace {
            llm: self.llm.name(),
            mode: Mode::Facts,
            used_backup: true,
            ..Trace::default()
        };
        trace.time(
            "Graph gives all facts as text",
            started,
            format!("{} characters", facts.len()),
        );
        let mut messages = vec![Message::system(facts_system_prompt(&facts))];
        for turn in recent {
            messages.push(Message::user(turn.question.clone()));
            messages.push(Message::assistant(turn.answer.clone()));
        }
        messages.push(Message::user(question));
        let step_start = Instant::now();
        let reply = self.llm.chat(&messages).await?;
        trace.time("LLM writes the answer", step_start, reply.usage.summary());
        trace.total_ms = started.elapsed().as_millis() as u64;
        Ok(Turn {
            question: question.to_string(),
            answer: reply.text.trim().to_string(),
            trace,
        })
    }
}

/// The system message of the fast mode: the answer rules and all the class facts.
pub fn facts_system_prompt(facts: &str) -> String {
    format!("{ANSWER_PROMPT}\nALL CLASS FACTS\n{facts}")
}
