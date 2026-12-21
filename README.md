# kgrag_demo

A small demo that combines a Knowledge Graph with Large Language Models (LLMs).
All the code is in Rust.

## What the demo shows

The demo has data about a class of students and their families.
The data is in a Knowledge Graph in RDF.
The graph uses [Oxigraph](https://github.com/oxigraph/oxigraph).

The chat uses three sources:

```
                 +------------------+
  Question  ---> |       LLM        |  1. writes a SPARQL query
                 +------------------+
                          |
                          v
                 +------------------+
                 |   Class graph    |  2. runs the query (Oxigraph)
                 +------------------+
                          |
                          v
                 +------------------+
                 |     Wikidata     |  3. gives facts about the places
                 +------------------+
                          |
                          v
                 +------------------+
  Answer   <---  |       LLM        |  4. writes the answer
                 +------------------+     (and adds general knowledge)
```

The chat page shows each step.
Open "How I found this" below an answer.

## Quick start

1. Install Rust: <https://rustup.rs>.
2. Install Ollama: <https://ollama.com>.
3. Get a model:

   ```sh
   ollama pull llama3.2
   ```

4. Start the demo:

   ```sh
   cargo run
   ```

5. Open <http://localhost:3000> in your browser.

To try the chat with fictional data, load the demo file:

```sh
cargo run -- --load examples/demo.ttl
```

The demo file has four students: Ana, Luis, Sara and Omar.
These persons are not real.

## The pages

| Page        | What you can do                                              |
|-------------|--------------------------------------------------------------|
| `/`         | See the status: students, persons, places, LLM.              |
| `/students` | Add students. Write one first name on each line.             |
| `/students/{id}` | Add relatives. Set birth places. Remove data.           |
| `/chat`     | Ask questions in English or Spanish.                         |
| `/graph`    | Run SPARQL queries. See all the data as Turtle.              |

## Privacy rules

- We keep only first names.
- All family data is voluntary.
- A student can give no family data. This is fine.
- Each name and each birth place is optional.
- You can remove a person at any time.
- If you remove a student, we also remove the family of the student.
- The data stays on your computer, in `data/graph.ttl`.
- Wikidata gets only the place names that you search.
- With a local LLM (Ollama), no data goes to the Internet.
- With a remote LLM API, the questions and the query results go to that API.

## Birth places and Wikidata

On the student page, click "change" next to a birth place.
Write the name of a city, a town or a country.
The demo searches Wikidata and shows a list.
Choose the correct place.

The demo stores the Wikidata IRI of the place, for example `wd:Q2807` for Madrid.
It also stores the English and Spanish names and the country.
Thus questions like "Who was born in Spain?" work with no Internet.

During the chat, the demo also asks Wikidata for more facts.
For example: the population and a short description.

If there is no Internet, you can keep the place as text only.
Set `WIKIDATA=off` to stop all calls to Wikidata.

## Use another LLM

Set these environment variables before `cargo run`.

| Variable       | Default                    | Meaning                                  |
|----------------|----------------------------|------------------------------------------|
| `LLM_PROVIDER` | `ollama`                   | `ollama` or `openai`.                    |
| `LLM_BASE_URL` | `http://localhost:11434`   | The address of the LLM server.           |
| `LLM_MODEL`    | `llama3.2`                 | The model name.                          |
| `LLM_API_KEY`  | (none)                     | The API key, if the server needs one.    |
| `KG_PORT`      | `3000`                     | The port of the web server.              |
| `KG_DATA_FILE` | `data/graph.ttl`           | The file for the graph.                  |
| `WIKIDATA`     | `on`                       | Set `off` if there is no Internet.       |

The `openai` provider works with all servers that use the OpenAI chat API.
For `openai`, the default address is `https://api.openai.com/v1`.

Examples:

```sh
# A bigger local model. It writes better SPARQL.
LLM_MODEL=qwen2.5:7b cargo run

# OpenAI
LLM_PROVIDER=openai LLM_MODEL=gpt-4o-mini LLM_API_KEY=sk-... cargo run

# LM Studio on this computer
LLM_PROVIDER=openai LLM_BASE_URL=http://localhost:1234/v1 LLM_MODEL=local-model cargo run

# Groq
LLM_PROVIDER=openai LLM_BASE_URL=https://api.groq.com/openai/v1 LLM_MODEL=llama-3.3-70b-versatile LLM_API_KEY=... cargo run
```

Small models can write wrong SPARQL.
The demo has two protections:

1. If the query fails, the LLM sees the error and tries one more time.
2. If the query gives no rows, the LLM also gets all the class facts as text.

To add a new type of LLM, implement the `Llm` trait in `src/llm.rs`.
The trait has only two functions.

## The data model

The graph uses a small vocabulary.
The prefix `kg:` is `http://example.org/kg#`.

| Term             | Meaning                                    |
|------------------|--------------------------------------------|
| `kg:Person`      | A class for all persons.                   |
| `kg:Student`     | A class for the students.                  |
| `kg:name`        | The first name of a person.                |
| `kg:gender`      | `"male"` or `"female"`.                    |
| `kg:hasParent`   | Links a person to a father or a mother.    |
| `kg:hasSibling`  | Links a person to a brother or a sister.   |
| `kg:bornIn`      | Links a person to a place.                 |
| `kg:country`     | Links a place to its country.              |
| `kg:description` | A short text about a place.                |
| `rdfs:label`     | The name of a place, in English and Spanish. |

We store only three family links: `hasParent`, `hasSibling` and `gender`.
All other relations come from these links:

| Relation      | SPARQL path                                  |
|---------------|----------------------------------------------|
| Grandparent   | `?s kg:hasParent/kg:hasParent ?g`            |
| Uncle or aunt | `?s kg:hasParent/kg:hasSibling ?u`           |
| Child         | `?child kg:hasParent ?s`                     |

Example in Turtle:

```turtle
person:p1 a kg:Person, kg:Student ;
    kg:name "Ana" ;
    kg:bornIn wd:Q2807 ;
    kg:hasParent person:p5 .

person:p5 a kg:Person ;
    kg:name "Juan" ;
    kg:gender "male" ;
    kg:bornIn wd:Q8717 .

wd:Q2807 a kg:Place ;
    rdfs:label "Madrid"@en, "Madrid"@es ;
    kg:country wd:Q29 .
```

## SPARQL examples

Try these queries on the `/graph` page.

Students and the countries where they were born:

```sparql
SELECT ?name ?country WHERE {
  ?s a kg:Student ; kg:name ?name ; kg:bornIn/kg:country? ?c .
  ?c a kg:Country ; rdfs:label ?country .
  FILTER(LANG(?country) = "es")
}
```

Students with a grandparent born in another country:

```sparql
SELECT DISTINCT ?name ?grandparent ?country WHERE {
  ?s a kg:Student ; kg:name ?name ;
     kg:bornIn/kg:country ?home ;
     kg:hasParent/kg:hasParent ?g .
  ?g kg:bornIn/kg:country ?c .
  ?c rdfs:label ?country .
  FILTER(?c != ?home && LANG(?country) = "en")
  OPTIONAL { ?g kg:name ?grandparent }
}
```

## Tests and TDD

Run all the tests:

```sh
cargo test
```

The tests do not need the Internet, Ollama or Wikidata.
They use fake services:

- `FakeLlm` gives replies from a list. It also keeps the messages that it got.
- `FakeWikidata` knows only Madrid and Spain.
- `tests/http_clients.rs` starts small fake HTTP servers on this computer.

We use Test-Driven Development (TDD). For each change:

1. **Red.** Write a small test for the new behavior. Run it. It must fail.
2. **Green.** Write the minimum code to make the test pass.
3. **Refactor.** Make the code clean. All tests must still pass.

The test names are sentences.
For example: `a_grandparent_with_no_known_parent_makes_a_parent_with_no_name`.
Thus the test list is also a specification.

One test checks the example queries in the LLM prompt.
If an example is wrong, the LLM learns wrong SPARQL.
This test stops that problem.

Before a commit, run:

```sh
cargo fmt
cargo clippy --all-targets
cargo test
```

## Project structure

| File                  | Content                                                |
|-----------------------|--------------------------------------------------------|
| `src/graph.rs`        | The family Knowledge Graph in Oxigraph.                |
| `src/relation.rs`     | The family relations: father, aunt, and others.        |
| `src/wikidata.rs`     | Places and the Wikidata API client.                    |
| `src/llm.rs`          | The `Llm` trait, the Ollama client, the OpenAI client. |
| `src/chat.rs`         | The chat engine and the two prompts.                   |
| `src/web/mod.rs`      | The web routes.                                        |
| `src/web/html.rs`     | The HTML pages.                                        |
| `src/config.rs`       | The settings from environment variables.               |
| `src/fakes.rs`        | Fake services for tests.                               |
| `examples/demo.ttl`   | Fictional demo data.                                   |
| `tests/`              | Integration tests.                                     |

## Ideas for the next steps

- Add more relations, for example cousins.
- Add other personal data, for example languages that a person speaks.
- Let the LLM also write SPARQL queries for the Wikidata endpoint.
- Show the family as a graph picture.
- Add a Spanish version of the web pages.
