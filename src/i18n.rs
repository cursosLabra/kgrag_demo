//! Two languages for the web pages: English and Spanish.
//!
//! How we choose the language of a page (content negotiation):
//!
//! 1. The `lang` parameter in the URL, for example `/students?lang=es`.
//! 2. The `lang` cookie. The language button sets it.
//! 3. The `Accept-Language` header of the browser.
//! 4. English.
//!
//! The texts work like gettext: the English text is the key.
//! `tr(Lang::Es, "Students")` gives "Estudiantes".
//! If a text has no translation, we show the English text.

/// A language of the web pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Lang {
    #[default]
    En,
    Es,
}

/// The name of the cookie that keeps the language.
pub const COOKIE: &str = "lang";

impl Lang {
    pub fn all() -> [Lang; 2] {
        [Lang::En, Lang::Es]
    }

    /// The code for HTML and HTTP: `en` or `es`.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Es => "es",
        }
    }

    /// The name of the language, in that language.
    pub fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Es => "Español",
        }
    }

    /// The other language. The language button shows it.
    pub fn other(self) -> Lang {
        match self {
            Lang::En => Lang::Es,
            Lang::Es => Lang::En,
        }
    }

    /// Read a code like `es`, `ES` or `es-ES`.
    pub fn from_code(code: &str) -> Option<Lang> {
        let main = code.trim().split(['-', '_']).next()?.to_ascii_lowercase();
        Lang::all().into_iter().find(|l| l.code() == main)
    }
}

/// Find the best language in an `Accept-Language` header, for example
/// `es-ES,es;q=0.9,en;q=0.8`. Return `None` if we know none of the languages.
pub fn from_accept_language(header: &str) -> Option<Lang> {
    let mut best: Option<(f32, Lang)> = None;
    for item in header.split(',') {
        let mut parts = item.split(';');
        let Some(lang) = parts.next().and_then(Lang::from_code) else {
            continue;
        };
        let q = parts
            .find_map(|p| p.trim().strip_prefix("q="))
            .and_then(|q| q.trim().parse::<f32>().ok())
            .unwrap_or(1.0);
        // For the same quality, the first language wins.
        if q > 0.0 && best.is_none_or(|(b, _)| q > b) {
            best = Some((q, lang));
        }
    }
    best.map(|(_, lang)| lang)
}

/// Find the value of the `lang` cookie in a `Cookie` header.
pub fn from_cookie(header: &str) -> Option<Lang> {
    header
        .split(';')
        .filter_map(|c| c.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .and_then(|(_, value)| Lang::from_code(value))
}

/// Choose the language of a request. See the module documentation for the order.
pub fn negotiate(query: Option<&str>, cookie: Option<&str>, accept_language: Option<&str>) -> Lang {
    query
        .and_then(Lang::from_code)
        .or_else(|| cookie.and_then(from_cookie))
        .or_else(|| accept_language.and_then(from_accept_language))
        .unwrap_or_default()
}

/// Translate a text. The English text is the key.
pub fn tr(lang: Lang, en: &'static str) -> &'static str {
    match lang {
        Lang::En => en,
        Lang::Es => spanish(en).unwrap_or(en),
    }
}

/// Translate a text with values. `{name}` in the text gets the value of `name`.
/// The values are not escaped: escape them first if they go into HTML.
pub fn trf(lang: Lang, en: &'static str, values: &[(&str, &str)]) -> String {
    let mut text = tr(lang, en).to_string();
    for (name, value) in values {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

/// Translate a text that is not known when we compile, for example an error message.
/// If the catalog does not have the text, we keep it.
pub fn tr_dynamic(lang: Lang, en: &str) -> String {
    match lang {
        Lang::En => en.to_string(),
        Lang::Es => CATALOG
            .iter()
            .find(|(key, _)| *key == en)
            .map(|(_, es)| es.to_string())
            .unwrap_or_else(|| en.to_string()),
    }
}

fn spanish(en: &str) -> Option<&'static str> {
    CATALOG.iter().find(|(key, _)| *key == en).map(|(_, es)| *es)
}

/// The Spanish texts. The English text is the key.
/// Keep the keys without double quotes: the completeness test reads them from the code.
pub const CATALOG: &[(&str, &str)] = &[
    // Menu and common texts
    ("Family Knowledge Graph", "Grafo de conocimiento familiar"),
    ("Home", "Inicio"),
    ("Students", "Estudiantes"),
    ("Chat", "Chat"),
    ("Compare", "Comparar"),
    ("Graph", "Grafo"),
    ("Change the language", "Cambiar el idioma"),
    ("Something went wrong", "Algo salió mal"),
    ("Go back", "Volver"),
    ("Save", "Guardar"),
    ("Add", "Añadir"),
    ("Remove", "Eliminar"),
    ("change", "cambiar"),
    ("not given", "sin datos"),
    ("No results.", "No hay resultados."),
    ("on", "activado"),
    ("off", "desactivado"),
    // Home page
    ("Knowledge Graphs + LLMs", "Grafos de conocimiento + LLM"),
    ("This demo has five parts.", "Esta demo tiene cinco partes."),
    (
        "add the students and, if they want, their family data.",
        "añade los estudiantes y, si quieren, los datos de su familia.",
    ),
    (
        "ask questions in English or Spanish.",
        "haz preguntas en inglés o en español.",
    ),
    (
        "see the RDF data and run SPARQL queries.",
        "mira los datos RDF y ejecuta consultas SPARQL.",
    ),
    (
        "compare two questions or two methods side by side.",
        "compara dos preguntas o dos métodos, uno al lado del otro.",
    ),
    (
        "All family data is voluntary. Each person can share only what they want. We keep only first names.",
        "Todos los datos familiares son voluntarios. Cada persona comparte solo lo que quiere. Solo guardamos nombres de pila.",
    ),
    ("Status", "Estado"),
    ("Persons", "Personas"),
    ("Places", "Lugares"),
    ("Triples", "Tripletas"),
    // Students
    ("First name", "Nombre"),
    ("Birth place", "Lugar de nacimiento"),
    (
        "There are no students. Add some names below.",
        "No hay estudiantes. Añade algunos nombres abajo.",
    ),
    ("Add students", "Añadir estudiantes"),
    (
        "Write one first name on each line. Do not write family names.",
        "Escribe un nombre en cada línea. No escribas apellidos.",
    ),
    ("(no name)", "(sin nombre)"),
    ("Remove this person?", "¿Eliminar a esta persona?"),
    (
        "No family data. This is fine.",
        "No hay datos familiares. No pasa nada.",
    ),
    ("All students", "Todos los estudiantes"),
    ("See the family graph (rudof)", "Ver el grafo familiar (rudof)"),
    ("Family", "Familia"),
    (
        "All family data is voluntary. Add only what the student wants to share.",
        "Todos los datos familiares son voluntarios. Añade solo lo que el estudiante quiere compartir.",
    ),
    ("Relation", "Relación"),
    ("Add a relative", "Añadir un familiar"),
    ("First name (optional)", "Nombre (opcional)"),
    (
        "If you add a grandparent, uncle or aunt, we also add the parent on that side. The parent can have no name.",
        "Si añades un abuelo, un tío o una tía, también añadimos el padre o la madre de ese lado. Puede no tener nombre.",
    ),
    (
        "Remove the student and all the family data?",
        "¿Eliminar al estudiante y todos los datos familiares?",
    ),
    (
        "Remove this student and all the family data",
        "Eliminar este estudiante y todos los datos familiares",
    ),
    // Family graph
    ("Back to {name}", "Volver a {name}"),
    ("Graph of {name}", "Grafo de {name}"),
    ("Family graph of {name}", "Grafo familiar de {name}"),
    ("Depth", "Profundidad"),
    ("Drawing", "Dibujo"),
    ("Layout", "Disposición"),
    ("Lines", "Líneas"),
    ("Default", "Por defecto"),
    ("Direction", "Dirección"),
    ("Top to bottom", "De arriba abajo"),
    ("Left to right", "De izquierda a derecha"),
    ("Spacing", "Espacio"),
    (
        "Physics (D3: other nodes move when you drag a node)",
        "Física (D3: los otros nodos se mueven al arrastrar un nodo)",
    ),
    (
        "Show details (types, genders, descriptions, Spanish names)",
        "Mostrar detalles (tipos, géneros, descripciones, nombres en español)",
    ),
    ("Show", "Mostrar"),
    (
        "Depth 1: parents, children, siblings and birth place. Depth 2: grandparents, uncles and aunts. Depth 3: their birth places.",
        "Profundidad 1: padres, hijos, hermanos y lugar de nacimiento. Profundidad 2: abuelos y tíos. Profundidad 3: sus lugares de nacimiento.",
    ),
    (
        "The layouts Layered, Circular and Radial use Graphviz in the browser. Direction applies to Force and Layered.",
        "Las disposiciones Por capas, Circular y Radial usan Graphviz en el navegador. La dirección se aplica a Fuerzas y Por capas.",
    ),
    (
        "rudof found {triples} triples in {time}.",
        "rudof encontró {triples} tripletas en {time}.",
    ),
    (
        "The picture is static. It needs Graphviz on the server, but no Internet.",
        "La imagen es estática. Necesita Graphviz en el servidor, pero no Internet.",
    ),
    (
        "You can move the nodes and zoom.",
        "Puedes mover los nodos y hacer zoom.",
    ),
    ("Family graph", "Grafo familiar"),
    (
        "Open the diagram in a new tab",
        "Abrir el diagrama en una pestaña nueva",
    ),
    ("The triples (Turtle)", "Las tripletas (Turtle)"),
    ("Force (nodes push each other)", "Fuerzas (los nodos se empujan)"),
    ("Layered (generations in rows)", "Por capas (generaciones en filas)"),
    ("Circular", "Circular"),
    (
        "Radial (rings around the student)",
        "Radial (anillos alrededor del estudiante)",
    ),
    (
        "Graphviz (static SVG, no Internet)",
        "Graphviz (SVG estático, sin Internet)",
    ),
    // Birth place
    ("Birth place of {name}", "Lugar de nacimiento de {name}"),
    ("Back", "Volver"),
    (
        "Wikidata has no place with this name.",
        "Wikidata no tiene ningún lugar con este nombre.",
    ),
    ("Use this place", "Usar este lugar"),
    (
        "Keep '{q}' as text only (no Wikidata link)",
        "Guardar '{q}' solo como texto (sin enlace a Wikidata)",
    ),
    ("Remove the birth place", "Eliminar el lugar de nacimiento"),
    ("City, town or country", "Ciudad, pueblo o país"),
    ("Search in Wikidata", "Buscar en Wikidata"),
    (
        "Start to type: Wikidata suggests places. We link the place to Wikidata. Then the chat can use more facts about it.",
        "Empieza a escribir: Wikidata sugiere lugares. Enlazamos el lugar con Wikidata. Así el chat puede usar más datos sobre él.",
    ),
    // Chat
    (
        "No questions yet. Try one of the examples.",
        "Todavía no hay preguntas. Prueba uno de los ejemplos.",
    ),
    (
        "Ask in English or Spanish. LLM: {llm}. Open 'How I found this' to see the steps.",
        "Pregunta en español o en inglés. LLM: {llm}. Abre 'Cómo lo encontré' para ver los pasos.",
    ),
    ("Show where the time goes", "Mostrar en qué se va el tiempo"),
    ("Write a question", "Escribe una pregunta"),
    ("Method", "Método"),
    ("Send", "Enviar"),
    ("Examples:", "Ejemplos:"),
    ("New conversation", "Nueva conversación"),
    ("Working...", "Trabajando..."),
    ("Who was born in Spain?", "¿Quién nació en España?"),
    (
        "Which students have grandparents born in another country?",
        "¿Qué estudiantes tienen abuelos nacidos en otro país?",
    ),
    (
        "How many students were born in each country?",
        "¿Cuántos estudiantes nacieron en cada país?",
    ),
    (
        "Where were the mothers of the students born?",
        "¿Dónde nacieron las madres de los estudiantes?",
    ),
    (
        "Which student has the biggest family in the graph?",
        "¿Qué estudiante tiene la familia más grande en el grafo?",
    ),
    (
        "Tell me something interesting about the birth places of the grandparents.",
        "Cuéntame algo interesante sobre los lugares de nacimiento de los abuelos.",
    ),
    ("Who was born in Andalucía?", "¿Quién nació en Andalucía?"),
    // Times and steps
    ("Time: {total} (LLM: {llm})", "Tiempo: {total} (LLM: {llm})"),
    ("Time: {total}", "Tiempo: {total}"),
    ("Step", "Paso"),
    ("Time", "Tiempo"),
    ("Detail", "Detalle"),
    (
        "Wikidata gives the regions of the birth places",
        "Wikidata da las regiones de los lugares de nacimiento",
    ),
    ("LLM writes the SPARQL query", "El LLM escribe la consulta SPARQL"),
    ("LLM corrects the SPARQL query", "El LLM corrige la consulta SPARQL"),
    ("Oxigraph runs the query", "Oxigraph ejecuta la consulta"),
    (
        "Wikidata gives facts about places",
        "Wikidata da datos sobre los lugares",
    ),
    (
        "Graph gives all facts as text",
        "El grafo da todos los hechos como texto",
    ),
    // The RAG method
    (
        "Graph gives the texts for the index",
        "El grafo da los textos para el índice",
    ),
    (
        "Embedding model makes vectors for new texts",
        "El modelo de embeddings hace vectores para los textos nuevos",
    ),
    (
        "Vector search finds the nearest texts",
        "La búsqueda vectorial encuentra los textos más cercanos",
    ),
    (
        "RAG method: the code wrote texts from the graph. A vector search found the texts nearest to the question. The LLM wrote the answer with these texts.",
        "Método RAG: el código escribió textos con el grafo. Una búsqueda vectorial encontró los textos más cercanos a la pregunta. El LLM escribió la respuesta con estos textos.",
    ),
    (
        "The vector search found {n} texts:",
        "La búsqueda vectorial encontró {n} textos:",
    ),
    ("Similarity", "Similitud"),
    ("Text", "Texto"),
    // The Wikidata method and the Wikidata facts of the grounding phase
    (
        "Wikidata method: the code linked the names to Wikidata identifiers. The LLM wrote a query for Wikidata. The code checked the query before Wikidata ran it.",
        "Método Wikidata: el código enlazó los nombres con identificadores de Wikidata. El LLM escribió una consulta para Wikidata. El código comprobó la consulta antes de que Wikidata la ejecutara.",
    ),
    ("1. The linked identifiers:", "1. Los identificadores enlazados:"),
    (
        "The code found these problems. The LLM corrected the query:",
        "El código encontró estos problemas. El LLM corrigió la consulta:",
    ),
    ("2. The query for Wikidata:", "2. La consulta para Wikidata:"),
    ("3. Wikidata gave {n} rows:", "3. Wikidata dio {n} filas:"),
    (
        "The {property} of {subject} is {value}",
        "{property} de {subject}: {value}",
    ),
    (
        "Wikidata has no property for the words '{property}'.",
        "Wikidata no tiene una propiedad para las palabras «{property}».",
    ),
    (
        "Wikidata has no {property} for {subject}.",
        "Wikidata no tiene {property} para {subject}.",
    ),
    (
        "Wikidata: the {property} of {subject} is {values}.",
        "Wikidata: {property} de {subject}: {values}.",
    ),
    (
        "Code links the names to Wikidata identifiers",
        "El código enlaza los nombres con identificadores de Wikidata",
    ),
    (
        "LLM writes the Wikidata query",
        "El LLM escribe la consulta para Wikidata",
    ),
    (
        "LLM corrects the Wikidata query",
        "El LLM corrige la consulta para Wikidata",
    ),
    ("Wikidata runs the query", "Wikidata ejecuta la consulta"),
    // Merge two persons
    (
        "No other person can be the same person.",
        "Ninguna otra persona puede ser la misma persona.",
    ),
    (
        "Merge the two persons? You cannot undo this.",
        "¿Unir las dos personas? No se puede deshacer.",
    ),
    ("Open the page of {person}", "Abrir la página de {person}"),
    // The router
    ("Automatic (router)", "Automático (router)"),
    (
        "A router chooses the method and the LLM for each question. If the code understands the question, it uses graph first. If not, the fast LLM sorts the question: simple questions go to the fast LLM, open or difficult questions go to the strong LLM.",
        "Un router elige el método y el LLM para cada pregunta. Si el código entiende la pregunta, usa primero el grafo. Si no, el LLM rápido clasifica la pregunta: las preguntas sencillas van al LLM rápido; las abiertas o difíciles, al LLM potente.",
    ),
    (
        "In the automatic method, the router chooses the LLM for each question.",
        "En el método automático, el router elige el LLM para cada pregunta.",
    ),
    ("router: fast", "router: rápido"),
    ("router: strong", "router: potente"),
    ("router: fast and strong", "router: rápido y potente"),
    ("Router:", "Router:"),
    (
        "The code understood the question ({intent}). No LLM call was necessary to choose.",
        "El código entendió la pregunta ({intent}). No hizo falta ninguna llamada al LLM para elegir.",
    ),
    (
        "The fast LLM sorted the question as {category}.",
        "El LLM rápido clasificó la pregunta como {category}.",
    ),
    (
        "The fast LLM gave no category (it wrote: {reply}). The router used the safe choice.",
        "El LLM rápido no dio ninguna categoría (escribió: {reply}). El router usó la opción segura.",
    ),
    (
        "The router chose the method {method} with the {tier} ({llm}).",
        "El router eligió el método {method} con el {tier} ({llm}).",
    ),
    ("a general question", "una pregunta general"),
    ("a simple fact about the class", "un dato sencillo de la clase"),
    (
        "a difficult question about the class",
        "una pregunta difícil sobre la clase",
    ),
    (
        "an open question about the class",
        "una pregunta abierta sobre la clase",
    ),
    (
        "a question about facts of the world",
        "una pregunta sobre datos del mundo",
    ),
    ("fast LLM", "LLM rápido"),
    ("strong LLM", "LLM potente"),
    // GraphRAG
    ("GraphRAG (communities)", "GraphRAG (comunidades)"),
    (
        "The code finds communities in the graph (usually families) and the LLM writes a report for each one. A question with names uses their facts and reports (local search). An open question uses all the reports (global search). 1 or more LLM calls.",
        "El código encuentra comunidades en el grafo (normalmente familias) y el LLM escribe un informe de cada una. Una pregunta con nombres usa sus hechos e informes (búsqueda local). Una pregunta abierta usa todos los informes (búsqueda global). 1 o más llamadas al LLM.",
    ),
    (
        "GraphRAG method: the code found {n} communities with the Louvain algorithm. The LLM has a report for each community ({new} new reports for this question).",
        "Método GraphRAG: el código encontró {n} comunidades con el algoritmo de Louvain. El LLM tiene un informe de cada comunidad ({new} informes nuevos para esta pregunta).",
    ),
    (
        "Local search: the question names {names}. The LLM got their facts and the reports of their communities.",
        "Búsqueda local: la pregunta nombra a {names}. El LLM recibió sus hechos y los informes de sus comunidades.",
    ),
    (
        "Global search: the question names no person or place of the graph. The LLM read all the reports and wrote the useful points (map). Then it wrote the answer with the best points (reduce).",
        "Búsqueda global: la pregunta no nombra ninguna persona ni lugar del grafo. El LLM leyó todos los informes y escribió los puntos útiles (map). Después escribió la respuesta con los mejores puntos (reduce).",
    ),
    ("Community", "Comunidad"),
    ("Members", "Miembros"),
    ("Report", "Informe"),
    ("Score", "Puntuación"),
    ("Point", "Punto"),
    // More than one LLM
    ("Graph first", "Primero el grafo"),
    ("LLM writes SPARQL", "El LLM escribe SPARQL"),
    ("All facts as text", "Todos los hechos como texto"),
    ("Vector RAG", "RAG vectorial"),
    ("Wikidata SPARQL", "SPARQL en Wikidata"),
    (
        "The code finds the answer in the graph and in Wikidata with fixed queries. The LLM only reads the question if the code does not understand it. 0 or 1 LLM calls.",
        "El código busca la respuesta en el grafo y en Wikidata con consultas fijas. El LLM solo lee la pregunta si el código no la entiende. 0 o 1 llamadas al LLM.",
    ),
    (
        "The LLM writes a SPARQL query for the class graph. The code runs it and adds facts from Wikidata. Then the LLM writes the answer. 2 LLM calls.",
        "El LLM escribe una consulta SPARQL para el grafo de la clase. El código la ejecuta y añade hechos de Wikidata. Después el LLM escribe la respuesta. 2 llamadas al LLM.",
    ),
    (
        "The LLM gets all the facts of the class graph as text and answers. No SPARQL, no Wikidata. 1 LLM call. Fast for a small class.",
        "El LLM recibe todos los hechos del grafo de la clase como texto y responde. Sin SPARQL ni Wikidata. 1 llamada al LLM. Rápido para una clase pequeña.",
    ),
    (
        "A vector search finds the texts made from the graph that are most similar to the question. The LLM answers with them. 1 LLM call.",
        "Una búsqueda vectorial encuentra los textos hechos a partir del grafo más parecidos a la pregunta. El LLM responde con ellos. 1 llamada al LLM.",
    ),
    (
        "The code links the names to Wikidata. The LLM writes a query for Wikidata, and the code checks it. 2 or more LLM calls.",
        "El código enlaza los nombres con Wikidata. El LLM escribe una consulta para Wikidata y el código la comprueba. 2 o más llamadas al LLM.",
    ),
    ("Method: {method} · LLM: {llm}", "Método: {method} · LLM: {llm}"),
    (
        "Cloud API: the questions and the class facts go to the Internet.",
        "API en la nube: las preguntas y los hechos de la clase van a Internet.",
    ),
    (
        "Local model: the class data stays on this computer.",
        "Modelo local: los datos de la clase se quedan en este ordenador.",
    ),
    ("cloud", "nube"),
    ("not available", "no disponible"),
    ("Models that are not available", "Modelos que no están disponibles"),
    (
        "Ask the same question in two ways, with two methods, or with two LLMs.",
        "Haz la misma pregunta de dos formas, con dos métodos, o con dos LLM.",
    ),
    ("Same question, other LLM", "Misma pregunta, otro LLM"),
    // The ontology
    (
        "On: the rules also give the schema.org terms.",
        "Activado: las reglas también dan los términos de schema.org.",
    ),
    (
        "Switch off the schema.org mappings",
        "Desactivar las correspondencias con schema.org",
    ),
    (
        "Off: the mappings are only documentation.",
        "Desactivado: las correspondencias son solo documentación.",
    ),
    (
        "Switch on the schema.org mappings",
        "Activar las correspondencias con schema.org",
    ),
    (
        "Try a query with schema.org terms",
        "Probar una consulta con términos de schema.org",
    ),
    ("Mappings to schema.org", "Correspondencias con schema.org"),
    (
        "The ontology maps the kg: terms to schema.org, for example kg:hasParent to schema:parent and kg:Person to schema:Person. Switch on the mappings to use them as rules. Then SPARQL queries can use the schema.org terms.",
        "La ontología relaciona los términos kg: con schema.org, por ejemplo kg:hasParent con schema:parent y kg:Person con schema:Person. Activa las correspondencias para usarlas como reglas. Así las consultas SPARQL pueden usar los términos de schema.org.",
    ),
    (
        "With the mappings, the graph has many more inferred triples. The setting is only in memory: after a restart, it is off. The data file does not change.",
        "Con las correspondencias, el grafo tiene muchas más tripletas inferidas. El ajuste está solo en memoria: después de reiniciar, está desactivado. El archivo de datos no cambia.",
    ),
    (
        "Show the rules of the mappings",
        "Ver las reglas de las correspondencias",
    ),
    ("The OWL ontology", "La ontología OWL"),
    (
        "The file ontology/family.ttl defines the classes and the properties, with mappings to schema.org. Some axioms are rules, for example a symmetric property, an inverse property or a property chain. The program translates these axioms to SPARQL 1.2 RL rules. The other rules (a test on the gender, or FILTER) are in rules/family.srl.",
        "El archivo ontology/family.ttl define las clases y las propiedades, con correspondencias a schema.org. Algunos axiomas son reglas, por ejemplo una propiedad simétrica, una propiedad inversa o una cadena de propiedades. El programa traduce estos axiomas a reglas de SPARQL 1.2 RL. Las otras reglas (una prueba sobre el género, o FILTER) están en rules/family.srl.",
    ),
    ("Show the ontology", "Ver la ontología"),
    (
        "The graph stores only a few basic links: kg:hasParent, kg:hasSibling, kg:gender, kg:enrolledIn and kg:teacher.",
        "El grafo guarda solo unos pocos enlaces básicos: kg:hasParent, kg:hasSibling, kg:gender, kg:enrolledIn y kg:teacher.",
    ),
    (
        "First the rules from the OWL axioms, then the rules of the file rules/family.srl. Both files are part of the program. Change them and run cargo run again.",
        "Primero las reglas de los axiomas OWL, después las reglas del archivo rules/family.srl. Los dos archivos son parte del programa. Cámbialos y ejecuta cargo run otra vez.",
    ),
    // People and courses
    ("People", "Personas"),
    ("Courses", "Cursos"),
    ("This demo has six parts.", "Esta demo tiene seis partes."),
    (
        "add persons and, if they want, their family data and occupations.",
        "añade personas y, si quieren, sus datos de familia y sus ocupaciones.",
    ),
    (
        "make courses and enroll students by hand or from a CSV table.",
        "crea cursos y matricula estudiantes a mano o desde una tabla CSV.",
    ),
    (
        "The relations below are from the point of view of this person.",
        "Las relaciones de abajo son desde el punto de vista de esta persona.",
    ),
    ("Remove only this person", "Quitar solo esta persona"),
    (
        "Remove this person and the family data?",
        "¿Quitar esta persona y los datos de su familia?",
    ),
    (
        "Remove this person and the family data",
        "Quitar esta persona y los datos de su familia",
    ),
    (
        "The second button also removes the relatives of this person. It does not remove relatives that are students or teachers: they have their own data.",
        "El segundo botón también quita los familiares de esta persona. No quita los familiares que son estudiantes o profesores: tienen sus propios datos.",
    ),
    ("All people", "Todas las personas"),
    (
        "All family data is voluntary. Add only what the person wants to share.",
        "Todos los datos de familia son voluntarios. Añade solo lo que la persona quiere compartir.",
    ),
    (
        "Is the relative already in the graph? For example, the father of another student, or a teacher. Choose this person in the list. Then the graph does not have the same person two times.",
        "¿El familiar ya está en el grafo? Por ejemplo, el padre de otro estudiante, o un profesor. Elige esa persona en la lista. Así el grafo no tiene la misma persona dos veces.",
    ),
    (
        "For example: engineer, teacher, nurse",
        "Por ejemplo: ingeniero, docente, enfermera",
    ),
    (
        "Start to type: Wikidata suggests occupations and professions. An occupation is not necessary. A person can have more than one.",
        "Empieza a escribir: Wikidata sugiere ocupaciones y profesiones. La ocupación no es necesaria. Una persona puede tener más de una.",
    ),
    (
        "Wikidata has no occupation with this name.",
        "Wikidata no tiene ninguna ocupación con este nombre.",
    ),
    ("Use this occupation", "Usar esta ocupación"),
    (
        "For example: a university or a school",
        "Por ejemplo: una universidad o un colegio",
    ),
    (
        "Start to type: Wikidata suggests items. If Wikidata does not have the institution, keep the name as text.",
        "Empieza a escribir: Wikidata sugiere elementos. Si Wikidata no tiene la institución, guarda el nombre como texto.",
    ),
    (
        "Wikidata has no item with this name.",
        "Wikidata no tiene ningún elemento con este nombre.",
    ),
    ("Use this institution", "Usar esta institución"),
    ("Gender: not given", "Género: sin indicar"),
    ("Female", "Femenino"),
    ("Male", "Masculino"),
    ("teaches", "enseña"),
    ("Teaches", "Enseña"),
    (
        "There are no people. Add a person below, or import the students of a course.",
        "No hay personas. Añade una persona abajo, o importa los estudiantes de un curso.",
    ),
    ("Gender", "Género"),
    ("Occupation", "Ocupación"),
    ("Add a person", "Añadir una persona"),
    (
        "Write only the first name. A person in a course is a student. The family, the occupation and the birth place go on the page of the person.",
        "Escribe solo el nombre de pila. Una persona en un curso es un estudiante. La familia, la ocupación y el lugar de nacimiento van en la página de la persona.",
    ),
    (
        "To import the students of a course from a CSV table, open the course.",
        "Para importar los estudiantes de un curso desde una tabla CSV, abre el curso.",
    ),
    ("Remove from the course", "Quitar del curso"),
    ("There is no other course.", "No hay otro curso."),
    ("Enroll", "Matricular"),
    ("About this person", "Sobre esta persona"),
    ("Add an occupation (Wikidata)", "Añadir una ocupación (Wikidata)"),
    ("(optional)", "(opcional)"),
    (
        "This person is not enrolled in a course.",
        "Esta persona no está matriculada en ningún curso.",
    ),
    ("There are no courses.", "No hay cursos."),
    ("Course", "Curso"),
    ("Year", "Año"),
    ("Institution", "Institución"),
    ("Location", "Lugar"),
    ("Teacher", "Profesor"),
    ("Add a course", "Añadir un curso"),
    ("Name of the course", "Nombre del curso"),
    (
        "No students yet. Add them below or import a CSV table.",
        "Todavía no hay estudiantes. Añádelos abajo o importa una tabla CSV.",
    ),
    ("All courses", "Todos los cursos"),
    ("Details", "Detalles"),
    ("Name", "Nombre"),
    ("Description", "Descripción"),
    ("Set the teacher", "Guardar el profesor"),
    (
        "The teacher is a person of the graph. Choose a person in the list, or write the name of a new person. To remove the teacher, leave both empty.",
        "El profesor es una persona del grafo. Elige una persona de la lista, o escribe el nombre de una persona nueva. Para quitar el profesor, deja los dos vacíos.",
    ),
    (
        "See these students on the People page",
        "Ver estos estudiantes en la página Personas",
    ),
    ("Add a student", "Añadir un estudiante"),
    (
        "Import students from a CSV table",
        "Importar estudiantes desde una tabla CSV",
    ),
    (
        "Choose a CSV file or paste the table. We read the column 'name' or 'nombre', or else the first column. We keep only the first word of each name. The next page shows what changes. Nothing changes before you confirm.",
        "Elige un archivo CSV o pega la tabla. Leemos la columna 'name' o 'nombre', o si no la primera columna. Guardamos solo la primera palabra de cada nombre. La página siguiente muestra qué cambia. Nada cambia antes de confirmar.",
    ),
    ("Check the table", "Revisar la tabla"),
    (
        "Remove the course? The persons stay in the graph.",
        "¿Quitar el curso? Las personas se quedan en el grafo.",
    ),
    ("Remove this course", "Quitar este curso"),
    (
        "The persons stay in the graph. They are only not enrolled in this course.",
        "Las personas se quedan en el grafo. Solo dejan de estar matriculadas en este curso.",
    ),
    (
        "Already in the course: do nothing",
        "Ya está en el curso: no hacer nada",
    ),
    ("Do not import", "No importar"),
    (
        "This name is already in the course.",
        "Este nombre ya está en el curso.",
    ),
    (
        "The graph has a person with this name. Is it the same person?",
        "El grafo tiene una persona con este nombre. ¿Es la misma persona?",
    ),
    ("Import students", "Importar estudiantes"),
    (
        "Two persons can have the same first name. For a name that is already in the graph, choose the person of the graph only if it is the same person.",
        "Dos personas pueden tener el mismo nombre. Para un nombre que ya está en el grafo, elige la persona del grafo solo si es la misma persona.",
    ),
    ("What to do", "Qué hacer"),
    ("Import", "Importar"),
    ("Occupation of {name}", "Ocupación de {name}"),
    ("Institution of {name}", "Institución de {name}"),
    ("Location of {name}", "Lugar de {name}"),
    ("A new person: {name}", "Una persona nueva: {name}"),
    ("The person of the graph: {person}", "La persona del grafo: {person}"),
    ("Import students into {course}", "Importar estudiantes en {course}"),
    (
        "Names in the table: {rows}. New names: {new}. Names that are also in the graph: {matched}. Nothing changed yet.",
        "Nombres en la tabla: {rows}. Nombres nuevos: {new}. Nombres que también están en el grafo: {matched}. Todavía no cambió nada.",
    ),
    ("No course", "Sin curso"),
    ("Choose a course", "Elige un curso"),
    (
        "There is no course with the identifier '{id}'.",
        "No hay ningún curso con el identificador '{id}'.",
    ),
    (
        "The name of the course must not be empty.",
        "El nombre del curso no debe estar vacío.",
    ),
    ("Choose an item first.", "Elige un elemento primero."),
    (
        "Choose a person or write a name.",
        "Elige una persona o escribe un nombre.",
    ),
    ("The table has no names.", "La tabla no tiene nombres."),
    (
        "After this change, a person has two fathers or two mothers. We did not change the graph.",
        "Después de este cambio, una persona tiene dos padres o dos madres. No cambiamos el grafo.",
    ),
    ("Choose a person", "Elige una persona"),
    ("See what changes", "Ver qué cambia"),
    ("Nothing.", "Nada."),
    ("The persons that become one", "Las personas que se unen en una"),
    ("The values that go away", "Los valores que se pierden"),
    ("The stored facts that go away", "Los hechos guardados que se quitan"),
    ("The new stored facts", "Los nuevos hechos guardados"),
    ("The new inferred relations", "Las nuevas relaciones inferidas"),
    (
        "The inferred relations that go away",
        "Las relaciones inferidas que se pierden",
    ),
    ("Confirm the merge", "Confirmar la unión"),
    ("Cancel", "Cancelar"),
    ("A new person", "Una persona nueva"),
    (
        "Is the relative already in the graph? For example, the father of another student. Choose this person in the list. Then the graph does not have the same person two times.",
        "¿El familiar ya está en el grafo? Por ejemplo, el padre de otro estudiante. Elige esa persona en la lista. Así el grafo no tiene la misma persona dos veces.",
    ),
    (
        "This card merges the student {name}. To join two parents, open the page of one parent.",
        "Esta tarjeta une al estudiante {name}. Para unir dos padres, abre la página de uno de ellos.",
    ),
    (
        "Warning: this merge joins the students {names} into one student. Their families also merge. Is this what you want?",
        "Atención: esta unión junta a los estudiantes {names} en un solo estudiante. Sus familias también se unen. ¿Es lo que quieres?",
    ),
    (
        "Merge {other} into {person}? Nothing changed yet. Check the changes below.",
        "¿Unir {other} con {person}? Todavía no cambió nada. Revisa los cambios de abajo.",
    ),
    ("Same person", "La misma persona"),
    (
        "Is this person also in the graph a second time? For example, two students have the same father. Choose the other entry and merge. This person keeps its values. The other entry adds the values that this person does not have, and all its family links.",
        "¿Esta persona está dos veces en el grafo? Por ejemplo, dos estudiantes tienen el mismo padre. Elige la otra entrada y únelas. Esta persona conserva sus valores. La otra entrada añade los valores que esta persona no tiene, y todos sus enlaces familiares.",
    ),
    (
        "The two persons had different values. We kept the values of the person that stays:",
        "Las dos personas tenían valores distintos. Conservamos los valores de la persona que queda:",
    ),
    ("The graph merged these persons:", "El grafo unió estas personas:"),
    (
        "The family rules ran again. They infer the new relations, for example: two students with the same father are siblings.",
        "Las reglas familiares se ejecutaron otra vez. Infieren las nuevas relaciones, por ejemplo: dos estudiantes con el mismo padre son hermanos.",
    ),
    ("{relation} of {student}", "{relation} de {student}"),
    (
        "{removed} is now the same node as {kept}.",
        "{removed} ahora es el mismo nodo que {kept}.",
    ),
    (
        "We did not keep the value {value} of kg:{property} of person:{id}.",
        "No conservamos el valor {value} de kg:{property} de person:{id}.",
    ),
    // The grounding phase
    (
        "The answer had no facts that the code can check.",
        "La respuesta no tenía hechos que el código pueda comprobar.",
    ),
    ("Open the query", "Abrir la consulta"),
    ("Fact", "Hecho"),
    ("Explanation", "Explicación"),
    (
        "The LLM listed the facts of the answer. The code checked each fact in the class graph (with the family rules) and in Wikidata.",
        "El LLM listó los hechos de la respuesta. El código comprobó cada hecho en el grafo de la clase (con las reglas familiares) y en Wikidata.",
    ),
    (
        "Some facts were wrong or missing. The LLM wrote the answer again with the check report. This was the first answer:",
        "Algunos hechos eran incorrectos o faltaban. El LLM escribió la respuesta otra vez con el informe de la comprobación. Esta fue la primera respuesta:",
    ),
    ("Ground the answer", "Comprobar la respuesta"),
    (
        "Check the facts of the answer in the class graph and in Wikidata, with explanations. Not for the graph-first method: it writes only facts of the graph.",
        "Comprueba los hechos de la respuesta en el grafo de la clase y en Wikidata, con explicaciones. No para el método «primero el grafo»: solo escribe hechos del grafo.",
    ),
    ("Grounding: {summary}", "Comprobación: {summary}"),
    ("MISSING", "FALTA"),
    ("declared by the class", "declarado por la clase"),
    ("inferred by a family rule", "inferido por una regla familiar"),
    ("class graph", "grafo de la clase"),
    (
        "Some facts in this answer are still wrong or incomplete. See the checks.",
        "Algunos hechos de esta respuesta todavía son incorrectos o incompletos. Mira las comprobaciones.",
    ),
    (
        "{relative} is the {relation} of {person}",
        "{relative} es {relation} de {person}",
    ),
    ("{person} is a student", "{person} es estudiante"),
    (
        "{n} students were born in {place}",
        "{n} estudiantes nacieron en {place}",
    ),
    ("{n} people were born in {place}", "{n} personas nacieron en {place}"),
    (
        "{city} is the capital of {country}",
        "{city} es la capital de {country}",
    ),
    (
        "{facts} facts: {ok} verified, {wrong} wrong, {unknown} cannot check. Missing people: {missing}.",
        "{facts} hechos: {ok} verificados, {wrong} incorrectos, {unknown} sin comprobar. Personas que faltan: {missing}.",
    ),
    ("{name} is not in the answer", "{name} no está en la respuesta"),
    (
        "The fixed query of the graph-first method gives: {names}.",
        "La consulta fija del método «primero el grafo» da: {names}.",
    ),
    (
        "{place} is in: {regions} (kg:locatedIn, from Wikidata).",
        "{place} está en: {regions} (kg:locatedIn, de Wikidata).",
    ),
    (
        "{name} was born in {place} (kg:bornIn).",
        "{name} nació en {place} (kg:bornIn).",
    ),
    (
        "Wikidata: {place} is in {region}.",
        "Wikidata: {place} está en {region}.",
    ),
    (
        "Wikidata: {place} is not in {region}.",
        "Wikidata: {place} no está en {region}.",
    ),
    (
        "{place} is not {region}, and it is not in {region}.",
        "{place} no es {region} y no está en {region}.",
    ),
    (
        "The graph gives these {relation} of {name}: {names}.",
        "El grafo da estos {relation} de {name}: {names}.",
    ),
    ("Rule: {rule}", "Regla: {rule}"),
    (
        "{name} (person:{id}) has the type kg:Student.",
        "{name} (person:{id}) tiene el tipo kg:Student.",
    ),
    (
        "{name} is in the graph, but not as a student.",
        "{name} está en el grafo, pero no como estudiante.",
    ),
    (
        "The graph has {n} students born in {place}.",
        "El grafo tiene {n} estudiantes nacidos en {place}.",
    ),
    (
        "The graph has {n} people born in {place}.",
        "El grafo tiene {n} personas nacidas en {place}.",
    ),
    (
        "Wikidata: the capital (P36) of {country} is {capital}.",
        "Wikidata: la capital (P36) de {country} es {capital}.",
    ),
    (
        "LLM lists the facts of the answer",
        "El LLM lista los hechos de la respuesta",
    ),
    (
        "Code checks the facts in the graph and in Wikidata",
        "El código comprueba los hechos en el grafo y en Wikidata",
    ),
    (
        "Graph finds the people that the answer forgot",
        "El grafo encuentra las personas que la respuesta olvidó",
    ),
    // The graph-first method
    ("Code reads the question", "El código lee la pregunta"),
    ("LLM reads the question", "El LLM lee la pregunta"),
    (
        "Graph runs a fixed SPARQL query",
        "El grafo ejecuta una consulta SPARQL fija",
    ),
    ("Wikidata finds the place", "Wikidata encuentra el lugar"),
    (
        "Wikidata tells which birth places are in the place",
        "Wikidata dice qué lugares de nacimiento están en el lugar",
    ),
    (
        "Graph gives the birth place and its regions",
        "El grafo da el lugar de nacimiento y sus regiones",
    ),
    (
        "Graph gives the relatives (with the family rules)",
        "El grafo da los familiares (con las reglas familiares)",
    ),
    (
        "Graph-first method: the code found the answer in the graph with a fixed SPARQL query. The LLM did not write facts.",
        "Método «primero el grafo»: el código encontró la respuesta en el grafo con una consulta SPARQL fija. El LLM no escribió hechos.",
    ),
    ("1. What the question asks:", "1. Qué pregunta la pregunta:"),
    ("Facts from Wikidata:", "Hechos de Wikidata:"),
    ("2. The fixed SPARQL query:", "2. La consulta SPARQL fija:"),
    (
        "The question has no fixed query. The LLM wrote a query:",
        "La pregunta no tiene una consulta fija. El LLM escribió una consulta:",
    ),
    (
        "3. The class graph gave {n} rows:",
        "3. El grafo de la clase dio {n} filas:",
    ),
    ("birth place unknown", "lugar de nacimiento desconocido"),
    (
        "I do not find the place {place} in the graph or in Wikidata.",
        "No encuentro el lugar {place} en el grafo ni en Wikidata.",
    ),
    (
        "Nobody in the graph was born in {place}.",
        "Nadie del grafo nació en {place}.",
    ),
    ("People born in {place}: {n}.", "Personas nacidas en {place}: {n}."),
    ("No student was born in {place}.", "Ningún estudiante nació en {place}."),
    ("Students born in {place}: {n}.", "Estudiantes nacidos en {place}: {n}."),
    (
        "No student has {relation} born in {place}.",
        "Ningún estudiante tiene {relation} nacidos en {place}.",
    ),
    (
        "Students with {relation} born in {place}: {n}.",
        "Estudiantes con {relation} nacidos en {place}: {n}.",
    ),
    ("{name} was born in {place}.", "{name} nació en {place}."),
    (
        "The graph does not have the birth place of {name}.",
        "El grafo no tiene el lugar de nacimiento de {name}.",
    ),
    (
        "The graph has no {relation} of {name}.",
        "El grafo no tiene {relation} de {name}.",
    ),
    ("The {relation} of {name}: {n}.", "Los {relation} de {name}: {n}."),
    (
        "The graph has no relatives of {name}.",
        "El grafo no tiene familiares de {name}.",
    ),
    (
        "The family of {name} in the graph:",
        "La familia de {name} en el grafo:",
    ),
    (
        "There are {n} students in the class: {names}.",
        "Hay {n} estudiantes en la clase: {names}.",
    ),
    (
        "There is nobody called {name} in the graph.",
        "No hay nadie llamado {name} en el grafo.",
    ),
    ("born in {place}", "nació en {place}"),
    ("LLM writes the answer", "El LLM escribe la respuesta"),
    ("LLM corrects the answer", "El LLM corrige la respuesta"),
    // How I found this
    ("How I found this", "Cómo lo encontré"),
    (
        "Fast method: the LLM got all the class facts as text. There was no SPARQL query and no Wikidata call.",
        "Método rápido: el LLM recibió todos los hechos de la clase como texto. No hubo consulta SPARQL ni llamada a Wikidata.",
    ),
    (
        "1. The LLM wrote this SPARQL query:",
        "1. El LLM escribió esta consulta SPARQL:",
    ),
    (
        "1. The LLM decided that the question needs no class data.",
        "1. El LLM decidió que la pregunta no necesita datos de la clase.",
    ),
    (
        "2. The class graph gave {n} rows:",
        "2. El grafo de la clase dio {n} filas:",
    ),
    ("3. Facts from Wikidata:", "3. Datos de Wikidata:"),
    (
        "4. The query gave no rows. The LLM also got all the class facts as text.",
        "4. La consulta no dio filas. El LLM también recibió todos los hechos de la clase como texto.",
    ),
    ("Check", "Comprobación"),
    ("VERIFIED", "VERIFICADO"),
    ("WRONG", "FALSO"),
    ("CANNOT CHECK", "NO SE PUEDE COMPROBAR"),
    ("{person} was born in {place}", "{person} nació en {place}"),
    ("{place} is in {region}", "{place} está en {region}"),
    (
        "The graph has no person with the name {name}.",
        "El grafo no tiene ninguna persona con el nombre {name}.",
    ),
    (
        "The graph has no birth place for {name}.",
        "El grafo no tiene lugar de nacimiento para {name}.",
    ),
    // Compare
    ("Compare two questions", "Comparar dos preguntas"),
    (
        "Ask the same question in two ways, or with two methods. LLM: {llm}.",
        "Haz la misma pregunta de dos formas, o con dos métodos. LLM: {llm}.",
    ),
    (
        "The two questions start at the same time. Ollama answers them in parallel only with {var}.",
        "Las dos preguntas empiezan a la vez. Ollama las responde en paralelo solo con {var}.",
    ),
    ("Ask both", "Preguntar las dos"),
    ("Copy A to B", "Copiar A en B"),
    ("Same question, other method", "Misma pregunta, otro método"),
    ("Write the question in one way", "Escribe la pregunta de una forma"),
    ("No answer yet.", "Todavía no hay respuesta."),
    ("No question.", "No hay pregunta."),
    ("Both done in {s} s.", "Las dos terminaron en {s} s."),
    ("Error:", "Error:"),
    (
        "List the people whose birth place is in Spain.",
        "Lista las personas cuyo lugar de nacimiento está en España.",
    ),
    // Graph page
    ("The Knowledge Graph", "El grafo de conocimiento"),
    ("SPARQL query", "Consulta SPARQL"),
    (
        "The prefixes kg:, person:, course:, place:, occupation:, wd:, schema:, rdf: and rdfs: are ready to use. The query cannot change the data.",
        "Los prefijos kg:, person:, course:, place:, occupation:, wd:, schema:, rdf: y rdfs: ya están declarados. La consulta no puede cambiar los datos.",
    ),
    ("Run", "Ejecutar"),
    ("All the data (Turtle)", "Todos los datos (Turtle)"),
    ("Download the file", "Descargar el archivo"),
    // Errors
    (
        "There is no person with the identifier '{id}'.",
        "No hay ninguna persona con el identificador '{id}'.",
    ),
    ("Choose a place first.", "Primero elige un lugar."),
    ("Write a question first.", "Primero escribe una pregunta."),
    ("The question failed: {error}", "La pregunta falló: {error}"),
    (
        "Wikidata is off. You can keep the place as text.",
        "Wikidata está desactivado. Puedes guardar el lugar como texto.",
    ),
    ("Unknown language: {code}", "Idioma desconocido: {code}"),
    ("Unknown relation '{relation}'.", "Relación desconocida: '{relation}'."),
    (
        "A student must have a first name.",
        "Un estudiante debe tener un nombre.",
    ),
    // Debug page
    ("Test the LLM settings", "Probar la configuración del LLM"),
    (
        "The debug page needs the LLM settings of the server.",
        "La página de depuración necesita la configuración del LLM del servidor.",
    ),
    ("not set", "no definida"),
    (
        "set: {n} characters, from the variable {var}. The page never shows the key.",
        "definida: {n} caracteres, de la variable {var}. La página nunca muestra la clave.",
    ),
    ("Chat endpoint", "Dirección del chat"),
    ("API key", "Clave de la API"),
    ("It works.", "Funciona."),
    ("It failed:", "Falló:"),
    ("Result", "Resultado"),
    ("Request", "Petición"),
    ("The same request with curl (Bash)", "La misma petición con curl (Bash)"),
    (
        "The command reads the key from the environment variable. Run it in the same shell as the server.",
        "El comando lee la clave de la variable de entorno. Ejecútalo en la misma shell que el servidor.",
    ),
    ("The same request in Nushell", "La misma petición en Nushell"),
    ("Response", "Respuesta"),
    ("HTTP status", "Estado HTTP"),
    ("no connection", "sin conexión"),
    ("Settings", "Configuración"),
    (
        "The settings come from environment variables. Change them and start the server again.",
        "La configuración viene de variables de entorno. Cámbialas y vuelve a arrancar el servidor.",
    ),
    ("Test question", "Pregunta de prueba"),
    ("Send a test question", "Enviar una pregunta de prueba"),
    ("List the models", "Listar los modelos"),
    (
        "The test sends only your question. It sends no class data. A cloud API can charge for it.",
        "La prueba envía solo tu pregunta. No envía datos de la clase. Una API en la nube puede cobrarla.",
    ),
    ("There is no API key.", "No hay clave de API."),
    ("The key has quotes. Remove them.", "La clave tiene comillas. Quítalas."),
    (
        "The key has spaces or line breaks. Remove them.",
        "La clave tiene espacios o saltos de línea. Quítalos.",
    ),
    (
        "The key starts with $. The shell did not replace the variable.",
        "La clave empieza por $. La shell no sustituyó la variable.",
    ),
    (
        "A Google API key usually starts with AIza.",
        "Una clave de API de Google suele empezar por AIza.",
    ),
    (
        "An Anthropic key usually starts with sk-ant-.",
        "Una clave de Anthropic suele empezar por sk-ant-.",
    ),
    (
        "An OpenAI key usually starts with sk-.",
        "Una clave de OpenAI suele empezar por sk-.",
    ),
    // Person pages
    ("student", "estudiante"),
    ("relative", "familiar"),
    ("Open the page of this person", "Abrir la página de esta persona"),
    ("Family of this person", "Familia de esta persona"),
    ("Remove this person", "Quitar esta persona"),
    (
        "This person is a relative. The relations below are from the point of view of this person.",
        "Esta persona es un familiar. Las relaciones de abajo son desde el punto de vista de esta persona.",
    ),
    (
        "Click a relation to open the page of that person. There you can add its family, for example the father of the father.",
        "Pulsa una relación para abrir la página de esa persona. Allí puedes añadir su familia, por ejemplo el padre del padre.",
    ),
    (
        "This person already has two parents.",
        "Esta persona ya tiene dos padres.",
    ),
    // Rules page
    ("Rules", "Reglas"),
    ("Family rules", "Reglas de la familia"),
    (
        "see how rules infer grandparents, uncles, aunts and cousins.",
        "mira cómo las reglas infieren abuelos, tíos y primos.",
    ),
    ("Inferred triples", "Tripletas inferidas"),
    ("See them with SPARQL", "Verlas con SPARQL"),
    (
        "No inferred triples yet. Add some family data.",
        "Aún no hay tripletas inferidas. Añade datos de la familia.",
    ),
    ("Property", "Propiedad"),
    ("The rules", "Las reglas"),
    (
        "The graph stores only three basic links: kg:hasParent, kg:hasSibling and kg:gender.",
        "El grafo guarda solo tres enlaces básicos: kg:hasParent, kg:hasSibling y kg:gender.",
    ),
    (
        "Rules in SPARQL 1.2 RL infer the other relations, for example kg:hasGrandfather, kg:hasAunt and kg:hasCousin. The rudof engine runs the rules after each change.",
        "Reglas en SPARQL 1.2 RL infieren las otras relaciones, por ejemplo kg:hasGrandfather, kg:hasAunt y kg:hasCousin. El motor de rudof ejecuta las reglas después de cada cambio.",
    ),
    (
        "The inferred triples are in a separate named graph. The data file keeps only the facts that people gave. SPARQL queries see both.",
        "Las tripletas inferidas están en un grafo con nombre aparte. El fichero de datos guarda solo los hechos que dio la gente. Las consultas SPARQL ven los dos.",
    ),
    (
        "The Turtle text on the Graph page shows only the stored facts.",
        "El texto Turtle de la página Grafo muestra solo los hechos guardados.",
    ),
    (
        "The file rules/family.srl. It is part of the program. Change it and run cargo run again.",
        "El fichero rules/family.srl. Es parte del programa. Cámbialo y ejecuta cargo run otra vez.",
    ),
    // Graph views
    ("Links", "Enlaces"),
    ("Declared and inferred", "Declarados e inferidos"),
    ("Only declared", "Solo declarados"),
    (
        "You see the declared links and the links that the rules inferred, for example kg:hasGrandfather. The inferred links are blue and dashed. See the Rules page.",
        "Ves los enlaces declarados y los enlaces que infirieron las reglas, por ejemplo kg:hasGrandfather. Los enlaces inferidos son azules y discontinuos. Mira la página Reglas.",
    ),
    (
        "You see only the declared links: the facts in the data file.",
        "Ves solo los enlaces declarados: los hechos del fichero de datos.",
    ),
    // SPARQL page
    (
        "More options and the queries of the system: SPARQL page",
        "Más opciones y las consultas del sistema: página SPARQL",
    ),
    (
        "Class graph (declared and inferred)",
        "Grafo de la clase (declarados e inferidos)",
    ),
    ("Class graph (only declared)", "Grafo de la clase (solo declarados)"),
    ("Wikidata Query Service", "Servicio de consultas de Wikidata"),
    ("{n} results in {s}.", "{n} resultados en {s}."),
    ("{n} results", "{n} resultados"),
    (
        "Students and their birth places",
        "Estudiantes y sus lugares de nacimiento",
    ),
    (
        "Grandparents (an inferred property)",
        "Abuelos (una propiedad inferida)",
    ),
    (
        "The same query with only the declared facts (no results)",
        "La misma consulta con solo los hechos declarados (sin resultados)",
    ),
    (
        "Grandparents with a property path (only declared facts)",
        "Abuelos con una ruta de propiedades (solo hechos declarados)",
    ),
    (
        "The regions of Madrid (the Wikidata query of the system)",
        "Las regiones de Madrid (la consulta a Wikidata del sistema)",
    ),
    ("Show the query", "Ver la consulta"),
    ("Open in the editor", "Abrir en el editor"),
    (
        "The system has run no query yet. Ask a question in the chat.",
        "El sistema aún no ha hecho ninguna consulta. Haz una pregunta en el chat.",
    ),
    ("Run on", "Ejecutar en"),
    (
        "Queries on Wikidata go to query.wikidata.org. Write the PREFIX lines that Wikidata does not know. Wikidata limits the number of queries.",
        "Las consultas a Wikidata van a query.wikidata.org. Escribe las líneas PREFIX que Wikidata no conoce. Wikidata limita el número de consultas.",
    ),
    ("Examples", "Ejemplos"),
    ("The queries of the system", "Las consultas del sistema"),
    (
        "The last SPARQL queries that the chat and the Wikidata steps ran. The newest first.",
        "Las últimas consultas SPARQL que hicieron el chat y los pasos de Wikidata. Primero las más nuevas.",
    ),
    ("Source", "Origen"),
    ("Query", "Consulta"),
    ("Chat: the query of the LLM", "Chat: la consulta del LLM"),
    (
        "Chat: the corrected query of the LLM",
        "Chat: la consulta corregida del LLM",
    ),
    ("Regions of the birth places", "Regiones de los lugares de nacimiento"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn we_read_language_codes() {
        assert_eq!(Lang::from_code("es"), Some(Lang::Es));
        assert_eq!(Lang::from_code("ES-es"), Some(Lang::Es));
        assert_eq!(Lang::from_code("en_GB"), Some(Lang::En));
        assert_eq!(Lang::from_code("fr"), None);
        assert_eq!(Lang::Es.other(), Lang::En);
    }

    #[test]
    fn the_browser_preference_uses_the_quality() {
        assert_eq!(from_accept_language("es-ES,es;q=0.9,en;q=0.8"), Some(Lang::Es));
        assert_eq!(from_accept_language("fr-FR, en;q=0.5, es;q=0.7"), Some(Lang::Es));
        assert_eq!(from_accept_language("en-US,en;q=0.9,es;q=0.8"), Some(Lang::En));
        assert_eq!(from_accept_language("es;q=0, en;q=0.1"), Some(Lang::En));
        assert_eq!(from_accept_language("de, fr"), None);
        assert_eq!(from_accept_language(""), None);
    }

    #[test]
    fn we_read_the_cookie() {
        assert_eq!(from_cookie("a=1; lang=es; b=2"), Some(Lang::Es));
        assert_eq!(from_cookie("language=es"), None);
        assert_eq!(from_cookie("lang=xx"), None);
    }

    #[test]
    fn the_url_wins_then_the_cookie_then_the_browser() {
        assert_eq!(negotiate(Some("en"), Some("lang=es"), Some("es")), Lang::En);
        assert_eq!(negotiate(None, Some("lang=en"), Some("es")), Lang::En);
        assert_eq!(negotiate(None, None, Some("es")), Lang::Es);
        assert_eq!(negotiate(Some("xx"), None, Some("es")), Lang::Es);
        assert_eq!(negotiate(None, None, None), Lang::En);
    }

    #[test]
    fn we_translate_with_values() {
        assert_eq!(tr(Lang::Es, "Students"), "Estudiantes");
        assert_eq!(tr(Lang::En, "Students"), "Students");
        assert_eq!(tr(Lang::Es, "A text with no translation"), "A text with no translation");
        assert_eq!(trf(Lang::Es, "Graph of {name}", &[("name", "Ana")]), "Grafo de Ana");
        assert_eq!(tr_dynamic(Lang::Es, "Choose a place first."), "Primero elige un lugar.");
        assert_eq!(tr_dynamic(Lang::Es, "Other error"), "Other error");
    }

    #[test]
    fn the_catalog_has_no_double_keys() {
        for (i, (key, _)) in CATALOG.iter().enumerate() {
            assert!(!CATALOG[i + 1..].iter().any(|(k, _)| k == key), "double key: {key}");
        }
    }

    /// Each text in `tr(lang, "...")`, `t("...")` and `trf(lang, "...", ...)` must have a Spanish text.
    #[test]
    fn all_the_texts_in_the_code_have_a_translation() {
        let files = [
            include_str!("web/html/mod.rs"),
            include_str!("web/html/person.rs"),
            include_str!("web/html/diagrams.rs"),
            include_str!("web/html/chat.rs"),
            include_str!("web/html/llm_debug.rs"),
            include_str!("web/html/rules.rs"),
            include_str!("web/html/sparql.rs"),
            include_str!("web/mod.rs"),
            include_str!("web/family.rs"),
            include_str!("web/chat.rs"),
            include_str!("web/knowledge.rs"),
            include_str!("web/llm_debug.rs"),
            include_str!("web/people.rs"),
            include_str!("web/courses.rs"),
            include_str!("web/html/people.rs"),
            include_str!("web/html/courses.rs"),
            include_str!("regions.rs"),
            include_str!("viz.rs"),
            include_str!("qa/mod.rs"),
            include_str!("qa/engine.rs"),
            include_str!("qa/turn.rs"),
            include_str!("qa/facts.rs"),
            include_str!("qa/sparql.rs"),
            include_str!("qa/graph_first.rs"),
            include_str!("qa/rag.rs"),
            include_str!("qa/wikidata.rs"),
            include_str!("qa/grounding.rs"),
            include_str!("qa/router.rs"),
            include_str!("qa/graphrag/mod.rs"),
        ];
        let mut missing: Vec<String> = Vec::new();
        for file in files {
            let file = &squeeze_calls(file);
            for marker in ["tr(lang, \"", "t(\"", "trf(lang, \"", "tf(\"", "tr_key(\""] {
                for (start, _) in file.match_indices(marker) {
                    // `get("` also ends with `t("`. The marker must start a name.
                    let before = file[..start].chars().next_back().unwrap_or(' ');
                    if before.is_alphanumeric() || before == '_' {
                        continue;
                    }
                    let part = &file[start + marker.len()..];
                    let Some(end) = part.find('"') else { continue };
                    let key = &part[..end];
                    if key.is_empty() || key.contains('\\') {
                        continue;
                    }
                    if spanish(key).is_none() && !missing.iter().any(|m| m == key) {
                        missing.push(key.to_string());
                    }
                }
            }
        }
        assert!(missing.is_empty(), "No Spanish text for: {missing:#?}");
    }

    /// Write calls on one line: `tr(\n    lang,\n    "..."` becomes `tr(lang, "..."`.
    /// Then the test also finds the texts of calls on many lines.
    fn squeeze_calls(code: &str) -> String {
        let mut out = String::new();
        let mut chars = code.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\n' && matches!(out.trim_end_matches(' ').chars().last(), Some('(') | Some(',')) {
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
                let trimmed = out.trim_end_matches(' ').len();
                out.truncate(trimmed);
                if out.ends_with(',') {
                    out.push(' ');
                }
                continue;
            }
            out.push(c);
        }
        out
    }

    #[test]
    fn the_test_reads_calls_on_many_lines() {
        assert_eq!(squeeze_calls("tr(\n    lang,\n    \"Hi\""), "tr(lang, \"Hi\"");
    }
}
