# Architecture

This document describes the structure of the code. It tells where each part is,
which part can use which part, and how to add a new part.

## The layers

The code has five layers. A layer can use the layers below it. It cannot use the layers above it.

```
┌──────────────────────────────────────────────────────────────────────┐
│ 5. Web              web/  (handlers)  web/html/  (pages)             │
├──────────────────────────────────────────────────────────────────────┤
│ 4. Question answering   qa/  (the chat engine and its methods)       │
├──────────────────────────────────────────────────────────────────────┤
│ 3. Outside services     llm/   wikidata.rs   embed.rs   regions.rs   │
├──────────────────────────────────────────────────────────────────────┤
│ 2. Knowledge Graph      graph/  relation.rs  rules.rs  owl.rs        │
│                         sparql_log.rs  roster.rs  viz.rs             │
├──────────────────────────────────────────────────────────────────────┤
│ 1. Base                 rdf.rs  error.rs  i18n.rs                    │
└──────────────────────────────────────────────────────────────────────┘
     config.rs and main.rs connect all the layers. fakes.rs is for tests.
```

Two notes:
- `graph` uses the `Place` type of `wikidata`, because the graph stores the places of Wikidata.
  But `wikidata` does not use `graph`. The shared types (`Table`, the namespaces, the prefixes)
  are in `rdf.rs`. Thus there is no dependency cycle.
- `regions.rs` uses the graph and Wikidata: it gets the regions of the birth places
  from Wikidata and stores them in the graph.

## The modules

| Module | What it does |
|--------|--------------|
| `rdf` | The namespaces (`kg:`, `person:`, `wd:`...), the SPARQL prefixes, the result `Table`, `shorten` and `normalize`. It uses no other module. |
| `error` | The `Error` type of the program. |
| `i18n` | English and Spanish: the catalog of texts and the choice of the language. |
| `graph/mod.rs` | `FamilyGraph`: the Oxigraph store, the Turtle file, the inference, the queries. |
| `graph/people.rs` | Add, read, change and remove persons and their family links. |
| `graph/courses.rs` | Courses, enrollment, teachers, institutions and occupations. |
| `graph/places.rs` | Birth places, place labels and regions. |
| `graph/merge.rs` | The merge of two persons, with a preview. |
| `graph/text.rs` | The graph as text for the LLM. |
| `relation` | The family relations (father, aunt...) as words and as SPARQL paths. |
| `rules`, `owl` | The inference: the OWL axioms become SPARQL 1.2 RL rules, then rudof runs all the rules. |
| `sparql_log` | The log of the SPARQL queries that the program runs. |
| `roster` | Read the names of a course from a CSV table. |
| `viz` | The diagrams of the graph, with rudof. |
| `llm/mod.rs` | The `Llm` trait, `Message`, `Reply` and `Usage`. The rest of the code uses only the trait. |
| `llm/ollama.rs`, `llm/openai.rs`, `llm/anthropic.rs` | One client for each type of API. |
| `llm/config.rs` | `LlmConfig`: the settings from the environment variables, and `LLM_MODELS`. |
| `llm/models.rs` | `ModelList`: the models that the app can use. The first model is the main model. |
| `llm/debug.rs` | One test request to an API, with all the details (for the debug page). |
| `wikidata` | The Wikidata client: search, places, regions, SPARQL. |
| `embed` | The embedding models for the RAG method. |
| `regions` | Get the regions of the birth places and store them in the graph. |
| `qa/engine.rs` | `ChatEngine`: the shared parts of all the methods and the choice of the method. |
| `qa/turn.rs` | `Mode`, `Turn`, `Trace`, `Timing`: the answer and the steps that made it. |
| `qa/facts.rs` | The fast method: all the facts as text. |
| `qa/sparql.rs` | The SPARQL method: the LLM writes SPARQL for the class graph. |
| `qa/graph_first.rs` | The graph-first method: the code reads the question and runs fixed queries. |
| `qa/rag.rs` | The RAG method: texts from the graph, a vector index, a search. |
| `qa/router.rs` | The automatic method: rules first, then the fast LLM sorts the question. It chooses the method and the fast or the strong LLM. |
| `qa/graphrag/` | The GraphRAG method: `communities.rs` (entity graph, Louvain), `reports.rs` (the community reports and their file), `mod.rs` (local and global search). |
| `qa/wikidata.rs` | The Wikidata method: the code links the names, the LLM writes a Wikidata query. |
| `qa/grounding.rs` | The grounding phase: list the facts of an answer, check them, explain them. |
| `web/mod.rs` | `App` (the shared state), the router, the languages and the errors. |
| `web/family.rs`, `web/people.rs`, `web/courses.rs`, `web/chat.rs`, `web/knowledge.rs`, `web/llm_debug.rs` | The handlers. Each file has its own `routes()`. |
| `web/html/` | The HTML of the pages. One file for each group of pages, `mod.rs` for the layout. |

## How a question goes through the system

1. The browser sends the question, the method, the LLM and the grounding option to `/chat` (`web/chat.rs`).
2. The handler asks `App::engine_for(model)` for the engine with the chosen LLM.
   This is cheap: all the engines share the graph, the caches and the vector index.
3. `ChatEngine::ask_grounded` (`qa/engine.rs`) gets the missing regions from Wikidata,
   then calls the function of the method, for example `ask_with_sparql` (`qa/sparql.rs`).
4. The method uses the graph, Wikidata and the LLM. It writes each step in the `Trace`.
5. If the grounding option is on, `qa/grounding.rs` checks the facts of the answer.
6. The handler keeps the `Turn` and the page shows the answer, the times and the steps.

## How to add a part

- **A new answer method**:
  1. Add a value to `Mode` in `qa/turn.rs`, with a key, a short label and a help text.
  2. Add a module in `qa/` with a function `ChatEngine::ask_...`. Write its steps in the `Trace`.
  3. Add the method to the `match` in `ChatEngine::ask_with` (`qa/engine.rs`).
  4. Write tests with `FakeLlm` and `FakeWikidata`.
- **A new type of LLM API**: add a client in `llm/` that implements `Llm`,
  add a `Provider` in `llm/config.rs` and a branch in `LlmConfig::build`.
- **A new page**: add a handler file in `web/` with its `routes()`, merge it in `web::router`,
  and add its HTML in `web/html/`. Put all the texts in the catalog of `i18n.rs`.
- **A new family relation**: add it in `relation.rs`, and a rule in `ontology/family.ttl`
  (or in `rules/family.srl` if OWL cannot express it).

## Rules for the code

- Each module has one job. Its first lines (`//!`) tell the job.
- The web layer has no logic about the graph or the LLM. It reads forms, calls the lower layers and shows the result.
- The question-answering layer does not know about HTTP or HTML.
- The outside services are behind traits (`Llm`, `PlaceService`, `Embedder`).
  The tests use fakes (`fakes.rs`) and need no network.
- The texts for people go through `i18n`. A test checks that each text has a Spanish translation.
