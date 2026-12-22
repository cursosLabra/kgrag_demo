# kgrag_demo

A small demo that combines a Knowledge Graph with Large Language Models (LLMs).
All the code is in Rust.

## What the demo shows

The demo has data about people: their families, their occupations, and the courses of the students.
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

This is the SPARQL method. It shows well how an LLM and a Knowledge Graph work together.
But a small LLM often writes a wrong query. Then the answer is wrong.
The default method is now the **graph-first method** (see below).

### The methods of the chat

The list "Method" on the chat page and on the compare page has short names.
Point to a name to see its help, or read the help line under the list.

| Name in the list    | What it does                                                                 | LLM calls |
|---------------------|------------------------------------------------------------------------------|-----------|
| Automatic (router) | The router chooses one of the methods below and the fast or the strong LLM for each question. | 0 or 1 + the method |
| Graph first         | The code finds the answer with fixed queries. The LLM only reads unclear questions. | 0 or 1 |
| LLM writes SPARQL   | The LLM writes SPARQL for the class graph. The code adds facts from Wikidata. | 2        |
| Wikidata SPARQL     | The code links the names to Wikidata. The LLM writes a Wikidata query.        | 2 or more |
| Vector RAG          | A vector search finds texts made from the graph. The LLM answers with them.   | 1         |
| GraphRAG (communities) | Communities of the graph and their reports. Local search for names, global search (map-reduce) for open questions. | 1 or more |
| All facts as text   | The LLM gets all the class facts as text.                                     | 1         |

Under each answer, a line tells the method and the LLM that wrote it.

The chat page shows each step.
Open "How I found this" below an answer.
Open "Time" below an answer to see where the time goes.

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
| `/people`   | See all persons. Add a person with a name, a gender and a course. Filter by course. |
| `/people/{id}` | The page of a person: gender, occupations, courses, family, birth place. Remove data. |
| `/people/{id}/graph` | See the family graph of a person. rudof draws it.  |
| `/courses`  | See all courses. Add a course.                               |
| `/courses/{id}` | Course details, the teacher, the students, the CSV import. |
| `/students` | The old list of students. It goes to `/people`.              |
| `/chat`     | Ask questions in English or Spanish.                         |
| `/compare`  | Ask two questions side by side. Compare the answers.         |
| `/graph`    | Run SPARQL queries. See all the data as Turtle.              |
| `/rules`    | See the family rules and the inferred triples.               |
| `/sparql`   | Run SPARQL queries. See the queries that the system ran.     |

## Languages: English and Spanish

All the pages are in English and in Spanish.
The server chooses the language of each page in this order:

1. The `lang` parameter in the URL, for example `/people?lang=es`.
2. The `lang` cookie. The language button sets it.
3. The language preference of the browser (the `Accept-Language` header).
4. English.

The language button is at the right of the menu. It has a globe icon.
It shows the other language. Click it to change the language.
You stay on the same page, and the cookie keeps the language for one year.

The server sends the headers `Content-Language` and `Vary: Accept-Language, Cookie`.
Thus caches keep a separate copy for each language.

These parts also change with the language:
- The family relations, for example "Abuela (lado de la madre)".
- The place names from Wikidata, for example "Sevilla (España)".
- The suggestions of the place autocomplete.
- The steps, the checks and the evidence of the chat.
- The error pages.

The chat answers in the language of the question, not in the language of the page.
The prompts for the LLM stay in English.

To add or change a text, edit the catalog in `src/i18n.rs`.
The English text is the key, as in gettext.
A test checks that each text in the code has a Spanish translation.

## Privacy rules

- We keep only first names.
- All family data is voluntary.
- A student can give no family data. This is fine.
- Each name and each birth place is optional.
- An occupation is optional.
- You can remove a person at any time. "Remove only this person" keeps the relatives.
  "Remove this person and the family data" also removes the relatives,
  but not the relatives that are students or teachers.
- The CSV import keeps only the first word of each name. It does not read other columns.
- The data stays on your computer, in `data/graph.ttl`.
- Wikidata gets only the words that you type in a search (places, occupations, institutions) and item identifiers.
  It never gets the names of persons.
- With a local LLM (Ollama), no data goes to the Internet.
- With a cloud LLM API (OpenAI, Gemini, Anthropic), the questions and the class facts go to that API.

## People and courses

All persons are on the page `/people`. A person is not a student by default.
**A person is a student if the person is enrolled in a course.**
A rule infers the type `kg:Student` from `kg:enrolledIn`. Thus the SPARQL queries,
the chat and the grounding still use `?p a kg:Student`.

On the page of a person:
- **Gender**: female, male, or not given. The graph refuses a change that gives a child two fathers or two mothers.
- **Occupation** (optional): "Add an occupation (Wikidata)" opens a search with autocomplete.
  Wikidata suggests only occupations and professions, for example "engineer" (Q81096) or "teacher" (Q37226).
  A person can have more than one occupation. If Wikidata does not have it, keep the name as text.
- **Courses**: enroll the person in a course, or remove the person from a course. The card also shows the courses that the person teaches.

On the page `/courses`, add a course. The page of a course has:
- **Details**: the name, the year (for example "2026-2027") and a description.
- **Institution**: a Wikidata item (for example a university), with autocomplete. Or a name as text only.
- **Location**: a place, as for a birth place.
- **Teacher**: a person of the graph. Choose a person in the list, or write the name of a new person.
  The teacher can also be a parent of a student, or a student of another course.
- **Students**: add a person of the graph, or a new person. Remove a student from the course (the person stays).
- **Import students from a CSV table** (see below).
- **Remove this course**: the persons stay in the graph.

Rules for courses (from the ontology and `rules/family.srl`):
- `?s kg:enrolledIn ?c` gives `?s a kg:Student`.
- `?s kg:enrolledIn ?c . ?c kg:teacher ?t` gives `?s kg:hasTeacher ?t`.
- Two students of the same course are classmates: `kg:hasClassmate`.

Old data files have `kg:Student` and no courses. When the demo loads such a file,
it makes the course "My class" and enrolls these students in it.
The page `/students` (the old list) now goes to `/people`.
"Add students" with one name on each line still works: the names go to the first course.

### Import the students of a course from a CSV table

1. Open the page of the course.
2. Choose a CSV file, or paste the table in the text box. Click "Check the table".
3. The next page shows each name. Nothing changes before you confirm.
4. For each name, choose what to do:
   - **A new person** (the default for a new name);
   - **The person of the graph**: the graph already has a person with this first name.
     Choose this only if it is the same person. Two persons can have the same first name;
   - **Already in the course: do nothing** (the default if a person with this name is already in the course);
   - **Do not import**.
5. Click "Import".

How the demo reads the table:
- The separator can be a comma, a semicolon or a tab. The demo uses the one in the first line.
- If the first line has a column "name", "first name", "nombre", "student", "alumno" (and some more),
  the demo uses this column. Else it uses the first column, and the first line is data.
- It keeps only the first word of each name ("Ana María" gives "Ana").
  "García, Ana" gives "Ana". Family names and other columns, for example emails, are not read.
- Fields in double quotes can have the separator.

Example:

```csv
Apellidos;Nombre;Email
García López;Ana María;ana@example.org
Pérez;Luis;luis@example.org
```

This gives two names: Ana and Luis.

## The family of a relative

On the page of a person, click a relation, for example "Father".
The page of the father opens. It shows his family from his point of view.
For example, the student is his "Child", and his father is "Father".

On this page, you can add the family of the father.
For example, add his father. For the student, this person is the grandfather.
Then open the page of the grandfather and add his father, and so on.

Rules:
- A person has only one father and one mother. To change one, change the name.
- A student has no gender in the data. Thus the student is a "Child" on the page of a parent.
- The chat also knows these links. The facts text has the part "OTHER FAMILY LINKS".
- If you remove a person, the relatives stay. The demo removes only the persons with no name, no data and no links
  (for example, a father with no name that it made for a grandfather).

## A relative that is already in the graph

Two students can have the same father, or a student can be the sibling of another student.
On the page of a person, "Add a relative" has a second list:
- **A new person** (the default): the graph adds a new person with the name in the text box.
- **A person of the graph**: the list shows each person with the relations to the students,
  for example "Juan: father of Ana". The graph adds only the link. It does not add a new person.

For example, add Juan as the father of Luis. The family rules then infer that Ana and Luis are siblings.

The graph checks the link. It changes nothing, and shows an error, if:
- the person has another gender than the relation (for example, a woman as a father);
- the person already has another father or mother;
- the link makes a person an ancestor of itself (for example, Ana as the father of her father).

## The same person two times: merge

Sometimes one person is in the graph two times.
For example, a teacher adds the father of Ana and the father of Luis as two new persons,
but they are the same man. Then merge the two entries.

1. Open the page of the person that stays, for example the father of Ana.
   (On a student page, the card merges the student, not a parent. The page shows a warning.)
2. In the card "Same person", choose the other entry, for example "(no name): father of Luis".
3. Click "See what changes". The preview page shows, with no change to the graph:
   - the persons that become one;
   - the values that go away (a name, a gender or a birth place that is different);
   - the stored facts that go away, and the new stored facts;
   - the new inferred relations, for example `Ana kg:hasSibling Luis`, and the inferred relations that go away;
   - a warning if the merge joins two students.
4. Click "Confirm the merge", or "Cancel".

What the merge does:
- All the links of the other entry go to this person. For example, Luis now has the father Juan.
- A value that this person does not have (name, gender, birth place) comes from the other entry.
  If both have a different value, this person keeps its value.
- A person has only one father and one mother. If the merged person now has two mothers,
  these two mothers are also the same person. The graph merges them too, and so on.
  Thus a merge of two students also merges their parents and grandparents.
  This is correct only if the two students are really the same person. Check the preview.
- The family rules run again. A rule infers that two persons with the same parent are siblings.

The graph refuses the merge, and changes nothing, if:
- the two persons have different genders;
- the graph links the two persons, for example as siblings or as a parent and a child
  (declared or inferred links);
- after the merge, a person is an ancestor of itself.

The preview runs the merge on a copy of the graph. Thus it shows exactly what the merge does.
A merge cannot be undone. Make a copy of `data/graph.ttl` first.

## Birth places and Wikidata

On the student page, click "change" next to a birth place.
Start to type the name of a city, a town or a country.
After two letters, Wikidata suggests places (autocomplete).
Click the correct place. The demo saves it at once.
Without JavaScript, the "Search in Wikidata" button also works.

The demo stores the Wikidata IRI of the place, for example `wd:Q2807` for Madrid.
It also stores the English and Spanish names and the country.
Thus questions like "Who was born in Spain?" work with no Internet.

During the chat, the demo also asks Wikidata for more facts.
For example: the population and a short description.

If there is no Internet, you can keep the place as text only.
Set `WIKIDATA=off` to stop all calls to Wikidata.

### Regions of the birth places

A city is in a province, a region, a country and a continent.
Before the first question, the demo asks Wikidata for these larger places.
It uses the Wikidata Query Service (properties P131, P17 and P30).
It asks only one time for each birth place.
It stores the links as `kg:locatedIn` in the graph.

Thus a question like "Who was born in Andalucía?" works with all methods.
For example: Seville → Province of Seville → Andalusia → Spain → Europe.

You can use a Wikidata mirror with these settings:

| Variable          | Default                                  |
|-------------------|------------------------------------------|
| `WIKIDATA_API`    | `https://www.wikidata.org/w/api.php`     |
| `WIKIDATA_SPARQL` | `https://query.wikidata.org/sparql`      |
| `WIKIDATA_CONTACT`| Not set. Set your email address or a URL. |

### The Wikimedia rules for API clients

Wikimedia limits the number of requests from each client.
A client that breaks the rules gets "HTTP 429 Too Many Requests".
The demo follows these rules:

- The User-Agent header has a contact. Set `WIKIDATA_CONTACT` to your email address or a URL.
  Without a contact, Wikimedia can limit the demo much more.
- The demo sends one request at a time, with a short gap between requests.
- The demo keeps the answers in a cache. It does not ask the same thing twice.
- The autocomplete waits until you stop typing. The browser also keeps the answers.
- After HTTP 429, the demo sends no request until the time in `Retry-After` ends.
  The page tells you how long to wait. You can also keep the place as text.
- The demo accepts compressed (gzip) answers.

In fish:

```fish
set -gx WIKIDATA_CONTACT you@example.org
cargo run --release
```

In Nushell: `$env.WIKIDATA_CONTACT = "you@example.org"`. In Bash: `export WIKIDATA_CONTACT=you@example.org`.

## The graph-first method: correct answers

This is the default method. The idea: the Knowledge Graphs give the facts.
The LLM only helps to understand the question.

```
  Question ---> Code reads the question ----(clear)----+
                     |                                 |
                  (not clear)                          |
                     v                                 |
                LLM reads the question                 |
                (a small JSON object, no facts)        |
                     |                                 |
                     v                                 v
                Fixed SPARQL queries on the class graph (family rules, kg:locatedIn)
                and Wikidata, for places that are not in the graph
                     |
                     v
  Answer   <--- Code writes the answer (English or Spanish)
```

1. The code reads the question. It finds the names of persons and places
   of the graph, and words like "grandmother" or "abuela".
   Accents and case do not matter: "Andalucía" = "andalucia" = "Andalusia".
2. The code decides only if it knows all the words of the question.
   Else the LLM reads the question and writes a JSON object, for example
   `{"intent": "born_in", "place": "Andalucía", "relation": "grandmother"}`.
   The LLM also gets the earlier questions. Thus "And her mother?" works.
3. The code runs a fixed SPARQL query. The query was written and tested by hand.
   For a place that is not in the graph, the code asks Wikidata which birth places are in it.
4. The code writes the answer from the results. Thus the answer has only facts of the graph.

The questions with a fixed query:

| Question | Example |
|----------|---------|
| Who was born in a place (city, region, country, continent) | Who was born in Andalucía? / ¿Cuántos estudiantes nacieron en Europa? |
| Which students have a relative born in a place | Which students have a grandmother born in Spain? |
| Where a person was born, with the regions | Where was Ana born? |
| The relatives of a person, of one type | ¿Quiénes son los primos de Ana? |
| All the family of a person | Tell me the family of Luis. |
| The students of the class | Who is in the class? |

Other questions:

- A question with no class data (for example "What is the capital of Peru?"): the LLM answers.
- A question about the class with no fixed query: the chat uses the SPARQL method.
  "How I found this" tells this.

A clear question needs no LLM call. Then the answer takes some milliseconds.
A question that the LLM must read needs one short LLM call.
To add a new type of question, add an intent, a fixed query and a test in `src/qa/graph_first.rs`.

## The RAG method: compare with a vector database

RAG means Retrieval Augmented Generation. It is a common way to give data to an LLM.
The demo has a RAG method to compare it with the graph methods.

1. The code writes short texts from the graph:
   - one text for each person, with the family (also the inferred links) and the birth place with its regions,
   - one text for each place with births, also for the regions ("People born in Andalusia: ..."),
   - one text for the class.
2. An embedding model makes a vector for each text. The vectors are in a small vector index
   in the program. The index is also in the file `data/vectors.json`, next to the data file.
   After a change in the graph, only the new texts get new vectors.
3. For a question, the code makes a vector for the question.
   It finds the 6 texts with the nearest vectors (cosine similarity).
4. The LLM writes the answer with these texts (1 LLM call).

"How I found this" shows the texts and their similarity.

Install the default embedding model once:

```bash
ollama pull nomic-embed-text
```

| Variable         | Default                  | Meaning |
|------------------|--------------------------|---------|
| `EMBED_PROVIDER` | `ollama`                 | `ollama`, or `words`: a simple word count with no model |
| `EMBED_MODEL`    | `nomic-embed-text`       | Any Ollama embedding model, for example `bge-m3` |
| `EMBED_URL`      | `http://localhost:11434` | The Ollama server for the embeddings |

The embeddings are always local. The class data does not go to the Internet for the index.
`nomic-embed-text` works best in English. For questions in Spanish, also try a multilingual model like `bge-m3`.
With another model, the program makes all the vectors again.

### What to compare

On the Compare page, choose "Graph first" in A and "RAG" in B. Ask the same question. Look at:

- **Correctness.** The graph-first method uses all the data. RAG gives only 6 texts to the LLM.
  A question about many persons ("How many students were born in Europe?") needs many texts.
  The LLM can also count or read the texts wrongly.
- **Time.** RAG needs one LLM call with a long prompt. A clear question in the graph-first method needs no LLM call.
- **Flexibility.** RAG can answer questions that have no fixed query.
  The graph-first method then uses the SPARQL method.

## The GraphRAG method: communities and their reports

This method is a small version of [GraphRAG](https://arxiv.org/abs/2404.16130) (Microsoft Research).
On the chat page, set "Method" to **GraphRAG (communities)**.

1. **Communities.** The code makes an entity graph: the persons, their birth places and the courses.
   The family links are strong edges. The inferred links (grandparents, uncles and aunts, cousins)
   make a family a dense group. The links to the birth places and to the courses are weak edges.
   The **Louvain algorithm** puts the nodes in communities. In the class graph, a community is
   usually one family with its birth places.
2. **Reports.** The LLM writes a report for each community: a title and 3 to 5 sentences.
   The reports are in `data/communities.json`. If a community changes, only that community gets
   a new report. The first question can be slow: one LLM call for each community.
3. **Search.** The code looks for the names of persons and places of the graph in the question.
   - **Local search** (the question has names, for example "Who is the father of Ana?"):
     the LLM gets the facts of these persons and places and the reports of their communities. 1 LLM call.
   - **Global search** (the question has no names, for example "What do the families have in common?"):
     map-reduce. The LLM reads the reports in groups and writes the useful points with a score
     from 0 to 100 (map). Then it writes the answer with the best points and a short overview of the class (reduce).
     For a class, all the reports fit in one group: 2 LLM calls.

"How I found this" shows the communities, their members and their reports, the type of search,
and the points of the map step.

### What to compare

- **Open questions.** Global search reads the whole graph through the reports.
  Vector RAG sees only the 6 nearest texts. Try "What do the families have in common?" on the compare page.
- **Exact facts.** The reports are summaries. They can lose details. For "Who was born in Andalucía?",
  the graph-first method is better: it uses the regions and fixed queries.
- **Cost.** The reports cost LLM calls one time. After that, a local search needs 1 LLM call.

## The router: the method and the LLM for each question

On the chat page, set "Method" to **Automatic (router)**. The router chooses the method and the LLM
for each question. A small local LLM is fast and free. A large or cloud LLM is better for open or difficult questions.

1. **Rules first.** If the code of the graph-first method understands the question
   (for example "Who was born in Spain?"), the router uses the graph-first method with the fast LLM.
   There is no extra LLM call.
2. **The fast LLM sorts the question.** If not, the fast LLM gives one category:

| Category | Example | Method | LLM |
|----------|---------|--------|-----|
| general | "Hello", "What is a Knowledge Graph?" | All facts as text | fast |
| simple fact | "Who are the cousins of Ana?" | Graph first | fast |
| difficult | "How many students were born in each country?" | LLM writes SPARQL | strong |
| open | "What do the families have in common?" | GraphRAG | strong |
| world | "What is the population of the birth places?" | Wikidata SPARQL | strong |

If the fast LLM gives no category, the router uses the graph-first method with the fast LLM.

"How I found this" tells why the router chose the method and the LLM. The time table has the step
"Router chooses the method and the LLM". Under each answer: "Method: Automatic (router) → GraphRAG (communities) · LLM: ...".

Choose the two LLMs with `ROUTER_FAST` and `ROUTER_STRONG`. Each value is a key of the list of models:
the main model or a model of `LLM_MODELS`.

```bash
export LLM_MODEL=llama3.2:3b
export LLM_MODELS="anthropic:claude-haiku-5-5"
export ROUTER_FAST=ollama:llama3.2:3b          # the default: the first local model
export ROUTER_STRONG=anthropic:claude-haiku-5-5 # the default: the first cloud model
cargo run
```

- With no cloud model, the strong LLM is the largest local model, from its name (`qwen2.5:7b` before `llama3.2:3b`).
  With only one model, the router uses it for both roles: it still chooses the method.
- If a key is not in the list, or the model has an error, the server writes a note and uses the default.
- The list "LLM" marks the two models with "router: fast" and "router: strong".
  In the automatic method, the list is off: the router chooses the LLM.
- Privacy: with a cloud strong LLM, the router sends the open and difficult questions to the Internet.

## The grounding phase: check the facts and explain them

An LLM can make mistakes. For example, it can say that a person from Peru was born in Andalusia,
or forget a person in a list. The grounding phase checks the answer in the Knowledge Graphs.

On the chat page, select **Ground the answer**. On the compare page, each panel has the same box.
It works with the SPARQL, RAG and fast methods. The graph-first method needs no grounding:
the code writes its facts from the graph.

1. The method writes the answer, as usual.
2. The LLM lists the facts of the answer as JSON (one short LLM call). It does not add facts.
3. The code checks each fact. It does not use the LLM for this.

   | Fact | Example | Where the code checks it |
   |------|---------|--------------------------|
   | `born` | Ana was born in Andalusia | Class graph (`kg:bornIn`, `kg:locatedIn`), then Wikidata |
   | `located` | Seville is in Andalusia | Class graph, then Wikidata (P131, P17, P30, P361) |
   | `relation` | Rosa is the grandmother of Ana | Class graph, with the family rules |
   | `student` | Luis is a student | Class graph (`kg:Student`) |
   | `count` | 3 people were born in Spain | Class graph, with the regions |
   | `capital` | Lima is the capital of Peru | Wikidata (P36) |
   | `wikidata` | The population of Lima is 9.7 million | Wikidata: any property, see below |

4. If the code understands the question, it also runs the fixed query of the graph-first method.
   Then it finds the people that the answer forgot.
5. Each fact gets a result: VERIFIED, WRONG, CANNOT CHECK or MISSING.
6. If a fact is WRONG or a person is MISSING, the LLM gets the report and writes the answer again.
   The code checks the new answer too. If it is still wrong, the answer shows a warning.

Each check has an **explanation**. Each step of the explanation tells where it comes from:

- *declared by the class*: a fact that the class added, for example `Ana kg:hasParent Juan`.
- *inferred by a family rule*: the rule, and the facts that the rule used. For example:

  ```
  Ana kg:hasGrandmother Rosa.   Rule: RULE { ?x kg:hasGrandmother ?g } WHERE { ?x kg:hasGrandparent ?g . ?g kg:gender "female" }
      Ana kg:hasGrandparent Rosa.   Rule: RULE { ?x kg:hasGrandparent ?g } WHERE { ?x kg:hasParent ?p . ?p kg:hasParent ?g }
          Ana kg:hasParent Juan          (declared by the class)
          Juan kg:hasParent Rosa         (declared by the class)
      Rosa kg:gender "female"            (declared by the class)
  ```

  The rule engine does not keep the reason of each inferred triple. Thus the code finds it:
  it runs the body of the rule as a query, with the subject and the object of the triple.
- *Wikidata*: the regions of a place, or a fact like the capital of a country.
- *class graph*: the result of a query.

"Open the query" opens the query of the check on the SPARQL page.

### Other facts: the `wikidata` type

The LLM can add general knowledge to the answer, for example "Lima has 9.7 million people".
For these facts, the LLM writes only words: `{"type": "wikidata", "subject": "Lima", "property": "population", "value": "9700000"}`.
The LLM does not write SPARQL. The code does these steps:

1. It finds the subject with the Wikidata search: Lima = `wd:Q2868`.
2. It finds the property with the Wikidata search for properties: population = `wdt:P1082`.
3. It runs a fixed query: `SELECT ?value ?valueLabel WHERE { wd:Q2868 wdt:P1082 ?value . ... }`.
4. It compares the values. Names are the same if they are equal with no case and no accents,
   or if they have the same Wikidata identifier. Numbers are the same if the difference is 2 % or less.

If Wikidata has no property or no value, the result is CANNOT CHECK.

Cost: one more LLM call to list the facts. If the answer needs a correction, two more LLM calls.
The checks in the graph take some milliseconds.

Limits:
- The code checks only the seven types of facts. Other facts get no check.
- A small model can forget a fact in the list. Then the code does not check it.

## The Wikidata SPARQL method: the LLM writes a query for Wikidata

The LLM knows SPARQL, but a small model often invents Wikidata identifiers.
For example, it writes `wd:Q123456` for Seville. Then the query is wrong.
This method lets the code do the parts that the LLM does badly. These are the steps:

1. **The code links the names** before the LLM writes the query:
   - the birth places of the class graph, with the people born there:
     `wd:Q8717 = Seville. Born there: Paco.`
   - the other names in the question (words with a capital letter), with the Wikidata search;
   - the properties: the Wikidata search for the other words of the question
     (`population` gives `wdt:P1082`), and a short list of common properties.
2. **The LLM writes the query**, with the linked identifiers and an example.
3. **The code checks the query** before Wikidata runs it:
   - the syntax, with the SPARQL parser of Oxigraph (no network call);
   - the identifiers: each `wd:Q...` must be in the linked list.

   If the query has a problem, or Wikidata gives no results, the LLM gets the problem
   and writes the query again. It can try two more times.
4. **The LLM writes the answer** with the class facts, the linked items and the Wikidata results.
   The linked items tell the LLM which people were born in each place.

On the chat page, set "Method" to **Wikidata SPARQL**.
"How I found this" shows the linked identifiers, the problems, the query and the results.
"Open the query" opens the query on the SPARQL page, with Wikidata as the target.

Try: "Which students were born in a city with more than 1 million people?"

Cost: 2 LLM calls, and one more call for each correction. Some Wikidata searches.
This method needs Wikidata. Without a connection, it cannot answer.

### Ideas to make Wikidata queries better

The method uses the ideas of recent systems for questions over Knowledge Graphs:
link the entities first, check the query, and repair it with the error.
Other ideas, not in the demo:

- Show 2 or 3 real triples for each property. Then the LLM sees how Wikidata uses it.
- Choose the few-shot examples that are nearest to the question, with the RAG embedder.
- Ask the LLM for JSON with a schema (for example the `format` field of Ollama).
- Use a model fine-tuned for SPARQL. Small fine-tuned models can be better than larger general models.

## Compare two questions

The `/compare` page has two panels, A and B.
Each panel has a question and a method.
Click "Ask both". The two questions start at the same time.

Use it to:
- Ask the same question in two ways, for example in English and in Spanish.
- Ask the same question with two methods, for example RAG with grounding and the graph-first method.

The compare page does not change the chat conversation.
Ollama answers the two questions in parallel only with `OLLAMA_NUM_PARALLEL=2`.

## Use another LLM

Set these environment variables before `cargo run`.

| Variable       | Default                    | Meaning                                  |
|----------------|----------------------------|------------------------------------------|
| `LLM_PROVIDER` | `ollama`                   | `ollama`, `openai`, `gemini` or `anthropic`. |
| `LLM_BASE_URL` | (see the next table)       | The address of the LLM server.           |
| `LLM_MODEL`    | (see the next table)       | The model name.                          |
| `LLM_API_KEY`  | (none)                     | The API key. It wins over the provider variables below. |
| `KG_PORT`      | `3000`                     | The port of the web server.              |
| `KG_DATA_FILE` | `data/graph.ttl`           | The file for the graph.                  |
| `WIKIDATA`     | `on`                       | Set `off` if there is no Internet.       |
| `LLM_THINK`    | (model default)            | `off` stops the "thinking" of models like Qwen3. Ollama only. |
| `LLM_KEEP_ALIVE` | `30m`                    | How long Ollama keeps the model in memory. Ollama only. |
| `LLM_WARMUP`   | `on`                       | Load the model when the server starts. Ollama only. |
| `LLM_REASONING_EFFORT` | (none)             | For reasoning models: `none`, `minimal`, `low`, `medium` or `high`. OpenAI and Gemini only. |
| `LLM_MODELS`   | (none)                     | More models for the chat and the compare page, for example `ollama:qwen2.5:7b, anthropic:claude-haiku-5-5`. See "More than one LLM". |
| `ROUTER_FAST`  | first local model          | The fast LLM of the router, a key from the list of models, for example `ollama:llama3.2:3b`. See "The router". |
| `ROUTER_STRONG`| first cloud model          | The strong LLM of the router, for example `anthropic:claude-haiku-5-5`. With no cloud model: the largest local model. |

The providers:

| `LLM_PROVIDER` | Default address                                          | Default model         | Key variable |
|----------------|----------------------------------------------------------|-----------------------|--------------|
| `ollama`       | `http://localhost:11434`                                 | `llama3.2`            | (none)       |
| `openai`       | `https://api.openai.com/v1`                              | `gpt-4o-mini`         | `OPENAI_API_KEY` |
| `gemini`       | `https://generativelanguage.googleapis.com/v1beta/openai` | `gemini-flash-latest` | `GEMINI_API_KEY` or `GOOGLE_API_KEY` |
| `anthropic`    | `https://api.anthropic.com`                              | `claude-haiku-5-5`    | `ANTHROPIC_API_KEY` |

Notes:
- `openai` works with all servers that use the OpenAI chat API, for example LM Studio, vLLM and Groq.
- `gemini` uses the OpenAI-compatible endpoint of Google. Get a key in Google AI Studio.
- `anthropic` uses the Messages API. It marks the system prompt for the prompt cache.
  It allows 8192 output tokens, because the thinking of the model counts in this limit.
  If the answer stops at the limit, or Claude refuses the request, the chat shows an error.
  Thus the class facts are cheaper and faster from the second question.
- Model names change often. Check the model list of the provider, and set `LLM_MODEL`.
- A cloud provider needs a key. If the key is missing, the server stops with a clear message.
- The time table shows the tokens for all providers. Only Ollama gives the load time.

### More than one LLM

The main model comes from the variables above. `LLM_MODELS` adds more models.
Each entry is `provider:model`. Separate the entries with commas.
The model name can have `:`, for example `ollama:llama3.2:3b`.

```bash
export LLM_MODEL=llama3.2:3b
export LLM_MODELS="ollama:qwen2.5:7b, anthropic:claude-haiku-5-5, gemini:gemini-flash-latest"
export ANTHROPIC_API_KEY=...   # the key of each cloud provider, as above
export GEMINI_API_KEY=...
cargo run
```

```nu
$env.LLM_MODEL = "llama3.2:3b"
$env.LLM_MODELS = "ollama:qwen2.5:7b, anthropic:claude-haiku-5-5, gemini:gemini-flash-latest"
cargo run
```

Then:
- **Chat**: the form has the list "LLM". The first model is the default. The browser remembers the choice.
  Each answer shows the LLM that wrote it. All the models share the same conversation.
- **Compare**: each panel has its own list "LLM". "Same question, other LLM" copies the question, the method
  and the grounding of A to B, and chooses another LLM for B. Each answer shows the time and the LLM.
  You can also compare two models and two methods at the same time.
- **Test the LLM settings** (`/debug`): choose a model, then send a test request to it.

Rules:
- The keys come only from the provider variables: `OPENAI_API_KEY`, `GEMINI_API_KEY` (or `GOOGLE_API_KEY`)
  and `ANTHROPIC_API_KEY`. `LLM_BASE_URL` and `LLM_API_KEY` are only for the models of the main provider.
- A model with an error (for example no key, or no `:`) stays in the list as "not available", with the reason.
  The server does not stop. The console also shows the reason.
- The lists mark the cloud models with "(cloud)": with these models, the questions and the class facts go to the Internet.
- `LLM_THINK`, `LLM_KEEP_ALIVE` and `LLM_REASONING_EFFORT` are the same for all the models.
- When the server starts, it warms up the main model and the other local (Ollama) models, one after the other.
  It sends nothing to the other cloud models: a cloud API can charge for it.
- Two Ollama models need memory for both. By default, Ollama can unload one model to load the other.
  Then the first answer after a change is slow. `OLLAMA_MAX_LOADED_MODELS=2` keeps both in memory if there is space.
  For the compare page, `OLLAMA_NUM_PARALLEL=2` lets Ollama answer the two panels at the same time.

### Privacy with a cloud API

With a cloud API, the questions and the class facts go to the provider.
The class facts are the first names, the family links and the birth places.
The server shows a note at the start when the LLM is a cloud API.
Ask the class before you use a cloud API. Ollama keeps all the data on your computer.

Do not write API keys in files of the repository.
Keep them in your shell profile or in a password manager.

### Examples in Bash

```sh
# A bigger local model. It writes better SPARQL.
LLM_MODEL=qwen2.5:7b cargo run

# OpenAI
export OPENAI_API_KEY=sk-...
LLM_PROVIDER=openai LLM_MODEL=gpt-4o-mini cargo run

# Google Gemini
export GEMINI_API_KEY=...
LLM_PROVIDER=gemini LLM_MODEL=gemini-flash-latest cargo run

# Anthropic Claude
export ANTHROPIC_API_KEY=sk-ant-...
LLM_PROVIDER=anthropic LLM_MODEL=claude-haiku-5-5 cargo run

# LM Studio on this computer (no key)
LLM_PROVIDER=openai LLM_BASE_URL=http://localhost:1234/v1 LLM_MODEL=local-model cargo run

# Groq
LLM_PROVIDER=openai LLM_BASE_URL=https://api.groq.com/openai/v1 LLM_MODEL=llama-3.3-70b-versatile LLM_API_KEY=... cargo run
```

### Examples in Nushell

```nu
# Google Gemini
$env.GEMINI_API_KEY = "..."
with-env { LLM_PROVIDER: "gemini", LLM_MODEL: "gemini-flash-latest" } { cargo run }

# Anthropic Claude
$env.ANTHROPIC_API_KEY = "sk-ant-..."
with-env { LLM_PROVIDER: "anthropic", LLM_MODEL: "claude-haiku-5-5" } { cargo run }

# OpenAI
$env.OPENAI_API_KEY = "sk-..."
with-env { LLM_PROVIDER: "openai", LLM_MODEL: "gpt-4o-mini" } { cargo run }
```

To keep a key for all sessions, add the `$env.... = "..."` line to `$nu.env-path`.

### Test the LLM settings

Open `http://localhost:3000/debug` (the home page also has a link).

- The page shows the settings: provider, address, model and chat endpoint.
- It never shows the API key. It shows only the variable name and the number of characters.
- It warns about usual key problems, for example quotes or spaces in the key.
- "Send a test question" sends one short question. It sends no class data.
- "List the models" shows the model names that your key can use.
- The page shows the request, the HTTP status and the full response of the API.
- It also shows the same request as a curl command and as a Nushell command.

### Test a key by hand

Run these commands in the same shell where you start the server.

Bash, Gemini:

```sh
# 1. Is the variable set? This shows only the length.
echo ${#GEMINI_API_KEY}

# 2. Which models can the key use?
curl -sS https://generativelanguage.googleapis.com/v1beta/openai/models \
  -H "Authorization: Bearer $GEMINI_API_KEY"

# 3. Send a short question.
curl -sS https://generativelanguage.googleapis.com/v1beta/openai/chat/completions \
  -H "Content-Type: application/json" \
  -H "Authorization: Bearer $GEMINI_API_KEY" \
  -d '{"model": "gemini-flash-latest", "messages": [{"role": "user", "content": "Say hello"}]}'
```

Nushell, Gemini:

```nu
# 1. Is the variable set? This shows only the length.
$env.GEMINI_API_KEY | str length

# 2. Which models can the key use?
http get --headers [Authorization $"Bearer ($env.GEMINI_API_KEY)"] https://generativelanguage.googleapis.com/v1beta/openai/models

# 3. Send a short question. --full and --allow-errors also show the status and the error body.
http post --full --allow-errors --content-type application/json --headers [Authorization $"Bearer ($env.GEMINI_API_KEY)"] https://generativelanguage.googleapis.com/v1beta/openai/chat/completions {model: "gemini-flash-latest", messages: [{role: "user", content: "Say hello"}]}
```

Usual errors:

| Answer of the API                                | Cause and fix                                                   |
|--------------------------------------------------|-----------------------------------------------------------------|
| HTTP 400, "Please pass a valid API key"          | The key is wrong, empty, or has quotes. Copy it again from Google AI Studio. |
| HTTP 403, "PERMISSION_DENIED"                    | The key cannot use the Generative Language API. Make a key in Google AI Studio. |
| HTTP 404, the model is not found                 | The model name is wrong. Use a name from the list of models.   |
| HTTP 429, "RESOURCE_EXHAUSTED"                   | You sent too many requests. Wait, or check the quota of your key. |
| The server stops: "needs an API key"             | The variable is not set in the shell that starts the server.   |

In Nushell, `$env.GEMINI_API_KEY = "..."` sets the key only in the current shell.
`with-env { ... } { cargo run }` sets it only for that command.

Small models can write wrong SPARQL.
The demo has two protections:

1. If the query fails, the LLM sees the error and tries one more time.
2. If the query gives no rows, the LLM also gets all the class facts as text.

To add a new type of LLM, implement the `Llm` trait (`src/llm/mod.rs`) in a new file in `src/llm/`.
The `Anthropic` client is a short example.
The trait has only two functions.

## Where the time goes

Each answer has a "Time" line, for example `Time: 2.21 s (LLM: 2.20 s)`.
Open it to see a table with one row for each step:

| Step                               | What the time shows                          |
|------------------------------------|----------------------------------------------|
| LLM writes the SPARQL query        | The first LLM call.                          |
| LLM corrects the SPARQL query      | Only if the first query failed.              |
| Oxigraph runs the query            | Usually less than 10 ms.                     |
| Wikidata gives facts about places  | Network calls. They run at the same time.    |
| Graph gives all facts as text      | Only if the query gave no rows.              |
| LLM writes the answer              | The second LLM call.                         |

Tick "Show where the time goes" to open all the time tables.
The browser remembers this choice.

For each LLM call, the detail column shows the numbers from the server:

- `load`: the time to load the model into memory. A high value means a cold start.
- `prompt`: the tokens that the model reads, and the time to read them.
- `output`: the tokens that the model writes, the time, and the speed in tokens per second.
- `thinking`: the length of the hidden "thinking" text. Thinking makes the answer slow.

Ollama sends all these numbers.
OpenAI-compatible servers usually send only the token counts.

Usually, almost all the time is in the two LLM calls.
Oxigraph is fast.
The demo keeps the Wikidata facts in a cache, so a second question about the same places is fast.

## Make the chat faster

This is a real example on a computer with no GPU (`qwen2.5-coder:3b`):

| Step                        | Time    | Detail                                          |
|-----------------------------|---------|-------------------------------------------------|
| LLM writes the SPARQL query | 24.61 s | load 4.65 s · prompt 926 tokens in 11.56 s · output 96 tokens in 8.38 s |
| LLM writes the answer       | 14.75 s | prompt 858 tokens in 12.95 s · output 23 tokens in 1.73 s |

How to read it:

- **Prompt: about 75 tokens/s.** The model reads the prompt slowly. This is typical for a CPU. It is 24.5 s of the 39.7 s.
- **Output: about 12 tokens/s.** Also typical for a CPU.
- **Load: 4.65 s.** The model was not in memory.

Do these steps, in this order.

### 1. Let Ollama keep both prompts in its cache

Ollama keeps the start of the last prompt in a cache.
If the next prompt has the same start, Ollama does not read that part again.
But the chat uses two different prompts, one after the other.
With one cache slot, each prompt removes the other one from the cache.

Give Ollama two slots. Start Ollama with this variable:

```sh
OLLAMA_NUM_PARALLEL=2 ollama serve
```

In Nushell:

```nu
with-env { OLLAMA_NUM_PARALLEL: "2" } { ollama serve }
```

Then, from the second question, the "prompt" time of the SPARQL step must be much shorter.
Check it in the time table.
Each slot uses more memory.

### 2. Use the fast method

On the chat page, set "Method" to **All facts as text**.

- The LLM gets all the class facts as text, and writes the answer in one call.
- There is no SPARQL query and no Wikidata call.
- The facts are at the start of the prompt. Thus Ollama can keep them in its cache.
- This works well for a class. For a very big graph, the SPARQL method is necessary.

The SPARQL method is better to show how a Knowledge Graph and an LLM work together.
The fast method is better for a fast conversation.
You can compare the two methods with the time table.

### 3. Warm up the model

When the server starts, the demo loads the model and reads the two prompts.
The model writes only one token.
Then the first question does not wait for the load.
The console shows `LLM warm-up done in ...`.
Set `LLM_WARMUP=off` to stop this.

### 4. Check the GPU

Run `ollama ps` while the model works.
The `PROCESSOR` column must show `GPU`.
If it shows `100% CPU`, Ollama does not use a GPU.
A GPU is usually 10 to 50 times faster than a CPU for the prompt.
On a Mac with Apple Silicon, Ollama uses the GPU automatically.

### 5. Other changes

- Use a smaller model, for example `qwen2.5-coder:1.5b`. It is faster, but makes more SPARQL errors.
- If the model thinks, set `LLM_THINK=off`.
- Keep the model in memory. The default `LLM_KEEP_ALIVE=30m` does this.

## Fast open-weight models

These models are open weight and are in the Ollama library.
Speeds change much between computers.
Use the "Time" table to compare them on your computer.

| Model                | Size   | Notes                                                        |
|----------------------|--------|--------------------------------------------------------------|
| `qwen2.5-coder:3b`   | 3B     | Very fast. Good at code. Good first try for SPARQL.          |
| `qwen2.5-coder:7b`   | 7B     | Better SPARQL. Needs about 6 GB of memory.                   |
| `qwen3:4b`           | 4B     | Good English and Spanish. Use it with `LLM_THINK=off`.       |
| `gemma3:4b`          | 4B     | Good in many languages.                                      |
| `llama3.2:3b`        | 3B     | The default. Fast, but makes more SPARQL errors.             |
| `qwen3:30b-a3b`      | 30B MoE | Uses only about 3B parameters for each token. Fast if you have about 20 GB of memory. |

For the SPARQL methods, and most for the Wikidata SPARQL method, use a coder model of 7B or more.
Models of 3B often write wrong Wikidata queries, also with the help of the code.

Example:

```sh
ollama pull qwen2.5-coder:7b
LLM_MODEL=qwen2.5-coder:7b cargo run
```

## The family graph (rudof)

On a student page, click "See the family graph (rudof)".
The demo uses [rudof](https://rudof-project.github.io) for two things:

1. rudof finds the neighbourhood of the student in the graph.
2. rudof draws the neighbourhood as an interactive diagram.

You can change these options:

| Option    | Meaning                                                                 |
|-----------|-------------------------------------------------------------------------|
| Depth     | The number of arcs from the student. Depth 3 shows the birth places of the grandparents. |
| Drawing   | Cytoscape.js, D3 or JointJS draw in the browser. Graphviz makes a static SVG on the server. |
| Layout    | Layered (the default), Force, Circular or Radial.                       |
| Lines     | Straight, curved, spline, polyline or orthogonal.                       |
| Direction | Top to bottom, or left to right. For the Force and Layered layouts.     |
| Spacing   | The space between the nodes, in pixels (10 to 200).                     |
| Physics   | D3 only. The other nodes move when you drag a node.                     |
| Details   | Also show the types, the genders, the descriptions and the Spanish names. |

The layouts:

- **Layered (default):** the nodes are in rows. It shows the generations well.
- **Force:** the nodes push each other. It needs no extra library. Use it if the browser has no Internet.
- **Circular:** the nodes are on circles.
- **Radial:** the nodes are on rings around the student.

The Layered, Circular and Radial layouts use Graphviz in the browser (WebAssembly).

The "Graphviz (static SVG)" drawing needs the Graphviz `dot` program on the server:

```sh
sudo apt install graphviz     # Debian or Ubuntu
brew install graphviz         # macOS
```

It does not need the Internet. Use it if the classroom has no Internet connection.

The neighbourhood has the outgoing arcs of the student, up to the depth.
It also has the incoming `kg:hasParent` arcs, which give the children.
The page also shows the triples of the neighbourhood as Turtle.

The interactive diagrams get their JavaScript libraries from the jsDelivr CDN.
Thus the browser needs an Internet connection to show them.

## The data model

The graph uses a small vocabulary.
The prefix `kg:` is `http://example.org/kg#`.

| Term             | Meaning                                    |
|------------------|--------------------------------------------|
| `kg:Person`      | A class for all persons.                   |
| `kg:Student`     | A class for the students. A rule infers it from `kg:enrolledIn`. |
| `kg:Course`      | A class for the courses.                   |
| `kg:enrolledIn`  | Links a person to a course.                |
| `kg:teacher`     | Links a course to its teacher (a person).  |
| `kg:year`        | The school year of a course, as text.      |
| `kg:institution` | Links a course to an institution (a Wikidata item or a local node). |
| `kg:location`    | Links a course to a place.                 |
| `kg:occupation`  | Links a person to an occupation (a Wikidata item or a local node). |
| `kg:name`        | The first name of a person.                |
| `kg:gender`      | `"male"` or `"female"`.                    |
| `kg:hasParent`   | Links a person to a father or a mother.    |
| `kg:hasSibling`  | Links a person to a brother or a sister.   |
| `kg:bornIn`      | Links a person to a place.                 |
| `kg:country`     | Links a place to its country.              |
| `kg:locatedIn`   | Links a place to a larger place (Wikidata P131, P17, P30). |
| `kg:description` | A short text about a place.                |
| `rdfs:label`     | The name of a place, an occupation or an institution, in English and Spanish. |

We store only three family links: `hasParent`, `hasSibling` and `gender`.
For the courses we store `enrolledIn` and `teacher`.
We store a sibling link in one direction only. A rule adds the other direction,
because `kg:hasSibling` is a symmetric property (in OWL: `owl:SymmetricProperty`).
Rules infer all other relations. See "Family rules" below.

Example in Turtle:

```turtle
course:c1 a kg:Course ;
    kg:name "Knowledge Graphs" ;
    kg:year "2026-2027" ;
    kg:teacher person:p17 .

person:p1 a kg:Person ;
    kg:name "Ana" ;
    kg:enrolledIn course:c1 ;
    kg:bornIn wd:Q2807 ;
    kg:hasParent person:p5 .

person:p5 a kg:Person ;
    kg:name "Juan" ;
    kg:gender "male" ;
    kg:occupation wd:Q81096 ;
    kg:bornIn wd:Q8717 .

wd:Q81096 a kg:Occupation ;
    rdfs:label "engineer"@en, "ingeniero"@es .

wd:Q2807 a kg:Place ;
    rdfs:label "Madrid"@en, "Madrid"@es ;
    kg:country wd:Q29 .
```

## The OWL ontology

The file `ontology/family.ttl` is a small OWL ontology in Turtle.
It defines the classes (`kg:Person`, `kg:Student`, `kg:Course`, `kg:Occupation`, `kg:Place`, ...)
and the properties, with labels in English and Spanish, domains and ranges.
The page `/ontology.ttl` gives the file. The Rules page shows it.

It also maps the terms to schema.org:

| kg: term | schema.org | Axiom |
|---|---|---|
| `kg:Person`, `kg:Course`, `kg:Place`, `kg:Occupation` | `schema:Person`, `schema:Course`, `schema:Place`, `schema:Occupation` | `owl:equivalentClass` |
| `kg:Country`, `kg:Institution` | `schema:Country`, `schema:EducationalOrganization` | `rdfs:subClassOf` |
| `kg:hasParent`, `kg:hasChild`, `kg:hasSibling` | `schema:parent`, `schema:children`, `schema:sibling` | `owl:equivalentProperty` |
| `kg:bornIn`, `kg:occupation` | `schema:birthPlace`, `schema:hasOccupation` | `owl:equivalentProperty` |
| `kg:name`, `kg:gender`, `kg:description` | `schema:givenName`, `schema:gender`, `schema:description` | `rdfs:subPropertyOf` |
| `kg:teacher`, `kg:institution`, `kg:location` | `schema:instructor`, `schema:provider`, `schema:location` | `rdfs:subPropertyOf` |
| `kg:country`, `kg:locatedIn` | `schema:containedInPlace` | `rdfs:subPropertyOf` |

### From OWL axioms to SPARQL RL rules

Many family rules are OWL axioms. For example:

```turtle
kg:hasSibling a owl:SymmetricProperty .
kg:hasChild owl:inverseOf kg:hasParent .
kg:hasGrandparent owl:propertyChainAxiom ( kg:hasParent kg:hasParent ) .
kg:hasAncestor a owl:TransitiveProperty .
kg:hasParent rdfs:subPropertyOf kg:hasAncestor .
kg:enrolledIn rdfs:domain kg:Student .
kg:hasTeacher owl:propertyChainAxiom ( kg:enrolledIn kg:teacher ) .
```

The program (`src/owl.rs`) translates these axioms to SPARQL 1.2 RL rules, as the OWL 2 RL profile tells:

| Axiom | Rule |
|---|---|
| `C rdfs:subClassOf D` | `RULE { ?x a D } WHERE { ?x a C }` |
| `C owl:equivalentClass D` | two `subClassOf` rules |
| `C owl:equivalentClass [ owl:onProperty P ; owl:someValuesFrom D ]` | `RULE { ?x a C } WHERE { ?x P ?y . ?y a D }` |
| `P rdfs:subPropertyOf Q` | `RULE { ?x Q ?y } WHERE { ?x P ?y }` |
| `P owl:equivalentProperty Q` | two `subPropertyOf` rules |
| `P owl:inverseOf Q` | `RULE { ?y Q ?x } WHERE { ?x P ?y }`, and back |
| `P a owl:SymmetricProperty` | `RULE { ?y P ?x } WHERE { ?x P ?y }` |
| `P a owl:TransitiveProperty` | `RULE { ?x P ?z } WHERE { ?x P ?y . ?y P ?z }` |
| `P owl:propertyChainAxiom ( P1 P2 )` | `RULE { ?x P ?z } WHERE { ?x P1 ?y . ?y P2 ?z }` |
| `P rdfs:domain C` | `RULE { ?x a C } WHERE { ?x P ?y }` |
| `P rdfs:range C` | `RULE { ?y a C } WHERE { ?x P ?y }` (not for data types like `xsd:string`) |

Each rule has a comment with its axiom. The Rules page shows all the rules.

Notes:
- By default, the translator uses only the axioms between `kg:` terms. The schema.org mappings are documentation:
  they do not add triples.
- The Rules page has the card **Mappings to schema.org**. Click "Switch on the schema.org mappings".
  Then the mappings are also rules, for example `RULE { ?x schema:parent ?y } WHERE { ?x kg:hasParent ?y }`,
  and the rules run again. Now SPARQL queries can use schema.org terms (the prefix `schema:` is ready to use):

  ```sparql
  SELECT ?child ?parent WHERE {
    ?c a schema:Person ; schema:parent ?p .
    OPTIONAL { ?c kg:name ?child }
    OPTIONAL { ?p kg:name ?parent }
  }
  ```

  The card has a link to this query, and it shows the rules of the mappings.
  With the mappings, the graph has many more inferred triples.
  The setting is only in memory: after a restart, it is off. The data file does not change.
  In code: `graph.set_schema_mappings(true)`.
- `kg:name` and `kg:description` have no domain, because courses and places also use them.
- The domains and ranges give no new triples for the data of the demo: the program already stores
  the types `kg:Person`, `kg:Place`, `kg:Course` and the others. Only `kg:Student` is new.
- A test checks that the new rules infer exactly the same triples as the old rules
  (in `tests/fixtures/rules_before_owl.srl`, all in SPARQL RL).

What stays in `rules/family.srl`, because OWL 2 RL cannot express it:
- A test on a value: `kg:hasFather` is `kg:hasParent` with `kg:gender "male"`.
  The same for mother, son, daughter, brother, sister, grandfather, grandmother, uncle and aunt.
- `FILTER(?a != ?b)`: two persons with the same parent are siblings, and two students of the same course
  are classmates. As an OWL chain (`kg:hasParent / kg:hasChild`), each person is also a sibling of itself.

The grounding phase explains an inferred fact with these rules. It prefers the rules that define a property
(a chain, or a test on a value) and it does not use a rule that makes a circle,
for example `hasGrandparent` from `hasGrandmother` and `hasGrandmother` from `hasGrandparent`.

## Family rules (SPARQL 1.2 RL)

The demo does not store grandparents, uncles, aunts or cousins.
Rules infer them from the three stored links.
The rules use SPARQL 1.2 RL, the SPARQL Rule Language (a W3C draft).
The rudof engine (`rudof_rl`) runs them.

The rules come from two files: the OWL axioms in `ontology/family.ttl` (see above), and `rules/family.srl`. An example:

```sparql
PREFIX kg: <http://example.org/kg#>
RULE { ?x kg:hasFather ?p } WHERE { ?x kg:hasParent ?p . ?p kg:gender "male" }
RULE { ?a kg:hasSibling ?b } WHERE { ?a kg:hasParent ?p . ?b kg:hasParent ?p . FILTER(?a != ?b) }
RULE { ?x kg:hasUncleOrAunt ?u } WHERE { ?x kg:hasParent ?p . ?p kg:hasSibling ?u }
RULE { ?x kg:hasAunt ?u } WHERE { ?x kg:hasUncleOrAunt ?u . ?u kg:gender "female" }
RULE { ?x kg:hasAncestor ?z } WHERE { ?x kg:hasParent ?y . ?y kg:hasAncestor ?z }
```

How it works:
- After each change, the demo runs the rules on the stored facts. For the demo data, this takes a few milliseconds.
- The inferred triples go to the named graph `<http://example.org/kg/inferred>`.
- The data file keeps only the stored facts. The Turtle text on the Graph page also shows only these facts.
- SPARQL queries see the stored facts and the inferred triples together.
- The student and person pages read the inferred links. The Rust code has no family logic.
- The family graph diagram shows the inferred links in blue, with dashed lines.
  The declared links stay black. Choose "Only declared" to hide the inferred links.
- The chat prompt lists the inferred properties. Thus the LLM can write `?s kg:hasAunt ?a`.
  This is simpler than a path, and small models make fewer errors.

The inferred properties:

| Property | Meaning |
|---|---|
| `kg:hasChild`, `kg:hasSon`, `kg:hasDaughter` | The children. |
| `kg:hasFather`, `kg:hasMother` | The parents, with the gender. |
| `kg:hasBrother`, `kg:hasSister` | The siblings, with the gender. Siblings go in both directions. |
| `kg:hasGrandparent`, `kg:hasGrandfather`, `kg:hasGrandmother` | The grandparents. |
| `kg:hasGrandparentFatherSide`, `kg:hasGrandparentMotherSide` | The grandparents on one side. |
| `kg:hasUncleOrAunt`, `kg:hasUncle`, `kg:hasAunt` | The siblings of a parent. |
| `kg:hasUncleOrAuntFatherSide`, `kg:hasUncleOrAuntMotherSide` | Uncles and aunts on one side. |
| `kg:hasCousin` | The children of an uncle or an aunt. |
| `kg:hasAncestor`, `kg:hasDescendant` | All generations. These rules are recursive. |
| `kg:Student` (a type) | A person enrolled in a course. |
| `kg:hasTeacher` | The teacher of a course of the student. |
| `kg:hasClassmate` | Another student of the same course. |

The page `/rules` shows the rules and the number of inferred triples for each property.
Each property has a link that runs a SPARQL query on the Graph page.

Notes:
- Two persons with the same parent are siblings (also half siblings).
- To change the rules, edit `ontology/family.ttl` or `rules/family.srl` and run `cargo run` again.
  The files are part of the program. A test checks that the rules compile.
- SPARQL 1.2 RL is a draft. The syntax can change in a new version of rudof.

## The SPARQL page

The page `/sparql` has three parts.

1. An editor. Choose where the query runs:
   - The class graph with the declared facts and the inferred triples (the default).
   - The class graph with only the declared facts. Thus you can compare the two.
   - The Wikidata Query Service. The demo sends the query with the same rules as other Wikidata requests:
     a contact in the User-Agent, one request at a time, and a cache.
2. Examples. Each example opens in the editor.
3. The queries of the system. The last 30 SPARQL queries that the system ran:
   - The query that the LLM wrote in the chat, and the corrected query after an error.
   - The Wikidata queries for the regions of the birth places.
   - The queries of the grounding phase ("Grounding: ...").

   For each query, the page shows the source, the time, and the number of results or the error.
   "Open in the editor" runs the same query again. Thus you can change it and see what happens.

The log is only in memory. It starts empty when the server starts.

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
     kg:hasGrandparent ?g .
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

The code has five layers: base, Knowledge Graph, outside services, question answering and web.
A layer uses only the layers below it. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
for the layers, the job of each module and how to add a part.

| Folder or file        | Content                                                |
|-----------------------|--------------------------------------------------------|
| `src/rdf.rs`          | Namespaces, SPARQL prefixes, the result table. No dependencies. |
| `src/graph/`          | The family Knowledge Graph in Oxigraph: people, courses, places, merge, text. |
| `src/relation.rs`     | The family relations: father, aunt, and others.        |
| `src/rules.rs`, `src/owl.rs` | The inference: OWL axioms to SPARQL 1.2 RL rules, run by rudof_rl. |
| `ontology/family.ttl` | The OWL ontology, with mappings to schema.org.         |
| `rules/family.srl`    | The family rules that OWL cannot express, in SPARQL 1.2 RL. |
| `src/sparql_log.rs`   | The log of the SPARQL queries of the system.           |
| `src/roster.rs`       | Read the names of a course from a CSV table.           |
| `src/viz.rs`          | The family graph diagrams with rudof.                  |
| `src/llm/`            | The `Llm` trait, the clients (Ollama, OpenAI-compatible, Anthropic), the settings, the model list and the debug tool. |
| `src/wikidata.rs`     | Places and the Wikidata API client.                    |
| `src/embed.rs`        | The embedding models: Ollama, or a word count with no model. |
| `src/regions.rs`      | The regions of the birth places, from Wikidata.        |
| `src/qa/`             | Question answering: the chat engine, one file for each method, the grounding phase. |
| `src/web/`            | The web server: one handler file for each group of pages. |
| `src/web/html/`       | The HTML pages: one file for each group of pages.      |
| `src/i18n.rs`         | The languages, the content negotiation and the Spanish texts. |
| `src/config.rs`       | The settings from environment variables.               |
| `src/fakes.rs`        | Fake services for tests.                               |
| `examples/demo.ttl`   | Fictional demo data.                                   |
| `tests/`              | Integration tests.                                     |

## Ideas for the next steps

- Add more relations, for example cousins.
- Add other personal data, for example languages that a person speaks.
- Import other columns of a CSV table, for example the birth place.
- Let the LLM also write SPARQL queries for the Wikidata endpoint.
- Check more types of facts, for example family relations.
- Add more languages, for example Catalan or Galician.
