//! The router: it chooses the method and the LLM for each question.
//!
//! 1. **Rules.** If the code of the graph-first method understands the question,
//!    the router uses the graph-first method with the fast LLM. There is no extra LLM call.
//! 2. **The fast LLM sorts the question** into one category:
//!
//! | Category  | Example                                         | Method            | LLM    |
//! |-----------|-------------------------------------------------|-------------------|--------|
//! | `General` | "Hello", "What is a Knowledge Graph?"           | All facts as text | fast   |
//! | `Fact`    | "Who are the cousins of Ana?"                   | Graph first       | fast   |
//! | `Complex` | "How many students were born in each country?"  | LLM writes SPARQL | strong |
//! | `Open`    | "What do the families have in common?"          | GraphRAG          | strong |
//! | `World`   | "What is the population of the birth places?"   | Wikidata SPARQL   | strong |
//!
//! If the LLM gives no category, the router uses the graph-first method with the fast LLM.

use crate::error::Result;
use crate::llm::{Llm, Message};
use crate::qa::graph_first::{Intent, find_in_question};
use crate::qa::{ChatEngine, Mode, Timing, Turn};
use std::sync::Arc;
use std::time::Instant;

/// The instructions for the fast LLM: sort the question.
pub const ROUTER_PROMPT: &str = r#"You sort the questions of a chat about a class. The class graph has people, their families, their birth places, their occupations and their courses. The questions can be in English or in Spanish.
Answer with one word:
GENERAL - the question needs no class data, for example a greeting or general knowledge.
FACT - a simple fact about one or a few people of the class.
COMPLEX - a question about the class that needs counting, grouping, comparing numbers or several steps.
OPEN - an open question about the class: compare families, summarize, find what is common or different.
WORLD - a question about facts of the world about the places or the people, for example the population of a city or the capital of a country.
Write only the word."#;

/// The type of a question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    General,
    Fact,
    Complex,
    Open,
    World,
}

impl Category {
    pub fn all() -> [Category; 5] {
        [
            Category::General,
            Category::Fact,
            Category::Complex,
            Category::Open,
            Category::World,
        ]
    }

    /// The word of the category in the reply of the LLM.
    pub fn word(self) -> &'static str {
        match self {
            Category::General => "GENERAL",
            Category::Fact => "FACT",
            Category::Complex => "COMPLEX",
            Category::Open => "OPEN",
            Category::World => "WORLD",
        }
    }

    /// The name for people.
    pub fn label(self) -> &'static str {
        match self {
            Category::General => "a general question",
            Category::Fact => "a simple fact about the class",
            Category::Complex => "a difficult question about the class",
            Category::Open => "an open question about the class",
            Category::World => "a question about facts of the world",
        }
    }

    /// The method and the LLM for the category.
    pub fn plan(self) -> (Mode, Tier) {
        match self {
            Category::General => (Mode::Facts, Tier::Fast),
            Category::Fact => (Mode::Graph, Tier::Fast),
            Category::Complex => (Mode::Sparql, Tier::Strong),
            Category::Open => (Mode::GraphRag, Tier::Strong),
            Category::World => (Mode::Wikidata, Tier::Strong),
        }
    }
}

/// Find the category in the reply of the LLM. The first category word wins.
pub fn parse_category(reply: &str) -> Option<Category> {
    let upper = reply.to_uppercase();
    Category::all()
        .into_iter()
        .filter_map(|c| upper.find(c.word()).map(|at| (at, c)))
        .min_by_key(|(at, _)| *at)
        .map(|(_, c)| c)
}

/// The fast LLM or the strong LLM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Fast,
    Strong,
}

impl Tier {
    pub fn label(self) -> &'static str {
        match self {
            Tier::Fast => "fast LLM",
            Tier::Strong => "strong LLM",
        }
    }
}

/// Who chose the route.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Chooser {
    /// The code understood the question. The text tells what the question asks.
    Rules(String),
    /// The fast LLM gave this category.
    Llm(Category),
    /// The LLM gave no category. The text is its reply.
    Fallback(String),
}

/// The decision of the router, for the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Route {
    pub chooser: Chooser,
    pub mode: Mode,
    pub tier: Tier,
    /// The name of the chosen LLM.
    pub llm: String,
}

/// The two LLMs of the router.
#[derive(Clone)]
pub struct RouterLlms {
    pub fast: Arc<dyn Llm>,
    pub strong: Arc<dyn Llm>,
}

impl ChatEngine {
    /// Use these two LLMs for the router. Without them, the router uses the LLM of the engine for both.
    pub fn with_router(mut self, fast: Arc<dyn Llm>, strong: Arc<dyn Llm>) -> Self {
        self.router = Some(RouterLlms { fast, strong });
        self
    }

    fn router_llms(&self) -> RouterLlms {
        self.router.clone().unwrap_or_else(|| RouterLlms {
            fast: self.llm.clone(),
            strong: self.llm.clone(),
        })
    }

    /// Choose the method and the LLM for a question. Return the route and the time of the step.
    pub async fn route(&self, history: &[Turn], question: &str) -> Result<(Route, Timing)> {
        let started = Instant::now();
        let llms = self.router_llms();
        let found = find_in_question(self, question);
        let intent = found.intent().filter(|i| !matches!(i, Intent::General | Intent::Other));
        let (chooser, (mode, tier), detail) = match intent {
            Some(intent) => (
                Chooser::Rules(intent.describe()),
                Category::Fact.plan(),
                "the code understands the question".to_string(),
            ),
            None => {
                let mut request = format!("Question: {question}");
                if let Some(last) = history.last() {
                    request = format!("Earlier question: {}\n{request}", last.question);
                }
                let reply = llms
                    .fast
                    .chat(&[Message::system(ROUTER_PROMPT), Message::user(request)])
                    .await?;
                match parse_category(&reply.text) {
                    Some(c) => (
                        Chooser::Llm(c),
                        c.plan(),
                        format!("{}, {}", c.word(), reply.usage.summary()),
                    ),
                    None => (
                        Chooser::Fallback(reply.text.trim().to_string()),
                        Category::Fact.plan(),
                        "no category".to_string(),
                    ),
                }
            }
        };
        let llm = match tier {
            Tier::Fast => llms.fast,
            Tier::Strong => llms.strong,
        };
        let route = Route {
            chooser,
            mode,
            tier,
            llm: llm.name(),
        };
        let timing = Timing {
            step: "Router chooses the method and the LLM".into(),
            ms: started.elapsed().as_millis() as u64,
            detail: format!("{detail} → {} with {}", mode.key(), route.llm),
        };
        Ok((route, timing))
    }

    /// The LLM of a route.
    pub(crate) fn route_llm(&self, route: &Route) -> Arc<dyn Llm> {
        let llms = self.router_llms();
        match route.tier {
            Tier::Fast => llms.fast,
            Tier::Strong => llms.strong,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeLlm, FakeWikidata, madrid};
    use crate::graph::FamilyGraph;

    fn engine(fast: Arc<FakeLlm>, strong: Arc<FakeLlm>) -> ChatEngine {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        ChatEngine::new(g, fast.clone(), Arc::new(FakeWikidata::default())).with_router(fast, strong)
    }

    #[test]
    fn we_read_the_category_of_the_llm() {
        assert_eq!(parse_category("OPEN"), Some(Category::Open));
        assert_eq!(parse_category("The answer is: world."), Some(Category::World));
        assert_eq!(parse_category("COMPLEX, not a FACT"), Some(Category::Complex));
        assert_eq!(parse_category("I do not know"), None);
    }

    #[tokio::test]
    async fn a_clear_question_needs_no_llm_to_choose() {
        let fast = FakeLlm::named("small", &[]);
        let strong = FakeLlm::named("big", &[]);
        let (route, _) = engine(fast.clone(), strong)
            .route(&[], "Where was Ana born?")
            .await
            .unwrap();
        assert!(matches!(route.chooser, Chooser::Rules(_)));
        assert_eq!(
            (route.mode, route.tier, route.llm.as_str()),
            (Mode::Graph, Tier::Fast, "small")
        );
        assert!(fast.calls().is_empty());
    }

    #[tokio::test]
    async fn an_open_question_goes_to_graphrag_with_the_strong_llm() {
        let fast = FakeLlm::named("small", &["OPEN"]);
        let strong = FakeLlm::named("big", &[]);
        let (route, timing) = engine(fast.clone(), strong)
            .route(&[], "What do the families have in common?")
            .await
            .unwrap();
        assert_eq!(route.chooser, Chooser::Llm(Category::Open));
        assert_eq!((route.mode, route.llm.as_str()), (Mode::GraphRag, "big"));
        assert!(timing.detail.contains("graphrag with big"), "{}", timing.detail);
        assert_eq!(fast.calls()[0][0].content, ROUTER_PROMPT);
    }

    #[tokio::test]
    async fn the_automatic_mode_answers_with_the_chosen_method_and_llm() {
        let fast = FakeLlm::named("small", &["GENERAL", "Hello! I help with the class graph."]);
        let strong = FakeLlm::named("big", &[]);
        let turn = engine(fast, strong)
            .ask_with(&[], "Hello, how are you?", Mode::Auto)
            .await
            .unwrap();
        assert_eq!(turn.answer, "Hello! I help with the class graph.");
        assert_eq!(turn.trace.mode, Mode::Facts);
        assert_eq!(turn.trace.llm, "small");
        let route = turn.trace.route.unwrap();
        assert_eq!(route.chooser, Chooser::Llm(Category::General));
        assert!(
            turn.trace
                .timings
                .iter()
                .any(|t| t.step == "Router chooses the method and the LLM")
        );
    }

    #[tokio::test]
    async fn no_category_uses_the_graph_first_method() {
        let fast = FakeLlm::named("small", &["Hmm."]);
        let (route, _) = engine(fast, FakeLlm::named("big", &[]))
            .route(&[], "Tell me a thing")
            .await
            .unwrap();
        assert_eq!(route.chooser, Chooser::Fallback("Hmm.".into()));
        assert_eq!(route.mode, Mode::Graph);
    }
}
