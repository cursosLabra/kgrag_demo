//! Start the web server.
//!
//! Usage:
//!   cargo run                              Start with the saved graph.
//!   cargo run -- --load examples/demo.ttl  Add the data of a Turtle file, then start.

use kgrag_demo::config::Config;
use kgrag_demo::graph::FamilyGraph;
use kgrag_demo::llm::ModelList;
use kgrag_demo::web::{App, IndexFiles, router};
use kgrag_demo::wikidata::{NoPlaces, PlaceService, WikidataClient};
use std::sync::Arc;

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    let graph = FamilyGraph::open(&config.data_file)?;

    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--load") {
        let file = args.get(i + 1).ok_or("--load needs a file name")?;
        graph.load_turtle(&std::fs::read_to_string(file)?)?;
        println!("Loaded {file}.");
    }

    let places: Arc<dyn PlaceService> = if config.wikidata {
        // `WIKIDATA_API` and `WIKIDATA_SPARQL` can point to a mirror or to a test server.
        let mut client = match std::env::var("WIKIDATA_API") {
            Ok(api) => WikidataClient::with_api(&api),
            Err(_) => WikidataClient::new(),
        };
        if let Ok(endpoint) = std::env::var("WIKIDATA_SPARQL") {
            client = client.with_sparql(&endpoint);
        }
        // Wikimedia asks each API client for a contact: an email address or a URL.
        let contact = std::env::var("WIKIDATA_CONTACT").ok();
        client = client.with_contact(contact.as_deref());
        if contact.is_none_or(|c| c.trim().is_empty()) {
            println!(
                "Note: set WIKIDATA_CONTACT to your email address or a URL. Wikimedia can limit clients without a contact."
            );
        }
        Arc::new(client)
    } else {
        Arc::new(NoPlaces)
    };
    let embedder = config.embed.build();
    let mut models = ModelList::from_specs(&config.models);
    for warning in models.set_roles(config.router_fast.as_deref(), config.router_strong.as_deref()) {
        println!("Note: {warning}");
    }
    let app = App::from_config(
        graph,
        models,
        places,
        config.wikidata,
        embedder.clone(),
        IndexFiles {
            vectors: Some(config.index_file()),
            communities: Some(config.communities_file()),
        },
    );
    println!("Data file: {}", config.data_file.display());
    println!("LLM: {}", app.engine.llm.name());
    if let Some(note) = config.llm.privacy_note() {
        println!("{note}");
    }
    for model in app.models.iter().skip(1) {
        match &model.error {
            None => println!(
                "Other LLM: {}{}",
                model.name,
                if model.cloud { " (cloud API)" } else { "" }
            ),
            Some(e) => println!("Other LLM: {} is not available: {e}", model.key),
        }
    }
    println!(
        "Router: fast LLM {}, strong LLM {} (ROUTER_FAST, ROUTER_STRONG)",
        app.models.fast().name,
        app.models.strong().name
    );
    println!("Wikidata: {}", if config.wikidata { "on" } else { "off" });
    println!(
        "Embeddings for the RAG method: {} (index: {})",
        embedder.name(),
        config.index_file().display()
    );
    println!("Test the LLM settings: http://localhost:{}/debug", config.port);

    if config.warm_up {
        // Load the model in the background. The server starts at once.
        let warm = app.clone();
        tokio::spawn(async move {
            // The main model (as before), then the other local models, one after the other.
            // We do not send test requests to the other cloud APIs: they can charge for them.
            for (_, model) in warm.models.iter().enumerate().filter(|(i, m)| *i == 0 || !m.cloud) {
                let Some(llm) = &model.llm else { continue };
                match warm.engine.with_llm(llm.clone()).warm_up().await {
                    Ok(text) => println!("{}: {text}", model.name),
                    Err(e) => println!("LLM warm-up failed for {}: {e}", model.name),
                }
            }
        });
    }
    let address = format!("0.0.0.0:{}", config.port);
    let listener = tokio::net::TcpListener::bind(&address).await?;
    println!("Open http://localhost:{} in your browser.", config.port);
    axum::serve(listener, router(app)).await?;
    Ok(())
}
