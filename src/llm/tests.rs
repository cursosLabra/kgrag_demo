use super::*;
use std::collections::HashMap;

#[test]
fn llm_models_adds_more_models() {
    let get = lookup(&[
        ("LLM_MODEL", "llama3.2:3b"),
        ("LLM_BASE_URL", "http://gpu:11434"),
        (
            "LLM_MODELS",
            "ollama:qwen2.5:7b, anthropic:claude-haiku-4-5,ollama:llama3.2:3b, openai:gpt-x, nomodel",
        ),
        ("ANTHROPIC_API_KEY", "a-key"),
    ]);
    let main = LlmConfig::from_lookup(&get).unwrap();
    let specs = model_specs(&main, &get);
    let keys: Vec<&str> = specs.iter().map(|s| s.key.as_str()).collect();
    // The main model is first. A model is not two times in the list.
    assert_eq!(
        keys,
        [
            "ollama:llama3.2:3b",
            "ollama:qwen2.5:7b",
            "anthropic:claude-haiku-4-5",
            "openai:gpt-x",
            "nomodel"
        ]
    );
    // The same provider uses LLM_BASE_URL. The model name can have ':'.
    let qwen = specs[1].config.as_ref().unwrap();
    assert_eq!(
        (qwen.base_url.as_str(), qwen.model.as_str()),
        ("http://gpu:11434", "qwen2.5:7b")
    );
    let claude = specs[2].config.as_ref().unwrap();
    assert_eq!(claude.base_url, "https://api.anthropic.com");
    assert!(claude.is_cloud() && !qwen.is_cloud());
    // No key, and a wrong entry: errors, not a crash.
    assert!(specs[3].config.as_ref().unwrap_err().contains("OPENAI_API_KEY"));
    assert!(specs[4].config.as_ref().unwrap_err().contains("provider:model"));
}

fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    move |key| map.get(key).cloned()
}

#[test]
fn the_default_is_a_local_ollama() {
    let config = LlmConfig::from_lookup(lookup(&[])).unwrap();
    assert_eq!(config.provider, Provider::Ollama);
    assert_eq!(config.base_url, "http://localhost:11434");
    assert_eq!(config.model, "llama3.2");
    assert_eq!(config.api_key, None);
    assert_eq!(config.build().name(), "ollama / llama3.2");
}

#[test]
fn we_can_change_to_an_openai_compatible_api() {
    let config = LlmConfig::from_lookup(lookup(&[
        ("LLM_PROVIDER", "OpenAI"),
        ("LLM_MODEL", "my-model"),
        ("LLM_API_KEY", "secret"),
    ]))
    .unwrap();
    assert_eq!(config.provider, Provider::OpenAi);
    assert_eq!(config.base_url, "https://api.openai.com/v1");
    assert_eq!(config.model, "my-model");
    assert_eq!(config.api_key.as_deref(), Some("secret"));
}

#[test]
fn gemini_uses_its_openai_endpoint_and_its_own_key_name() {
    let config = LlmConfig::from_lookup(lookup(&[("LLM_PROVIDER", "gemini"), ("GEMINI_API_KEY", "g-key")])).unwrap();
    assert_eq!(config.provider, Provider::Gemini);
    assert_eq!(
        config.base_url,
        "https://generativelanguage.googleapis.com/v1beta/openai"
    );
    assert_eq!(config.model, "gemini-flash-latest");
    assert_eq!(config.api_key.as_deref(), Some("g-key"));
    assert_eq!(config.build().name(), "gemini / gemini-flash-latest");
    assert!(config.privacy_note().unwrap().contains("class facts"));
}

#[test]
fn anthropic_has_its_own_client() {
    let config = LlmConfig::from_lookup(lookup(&[
        ("LLM_PROVIDER", "anthropic"),
        ("ANTHROPIC_API_KEY", "a-key"),
        // LLM_API_KEY wins over the provider variable.
        ("LLM_API_KEY", "main-key"),
    ]))
    .unwrap();
    assert_eq!(config.base_url, "https://api.anthropic.com");
    assert_eq!(config.api_key.as_deref(), Some("main-key"));
    assert_eq!(config.build().name(), "anthropic / claude-haiku-5-5");
}

#[test]
fn a_cloud_api_with_no_key_is_an_error() {
    let error = LlmConfig::from_lookup(lookup(&[("LLM_PROVIDER", "anthropic")])).unwrap_err();
    assert!(error.0.contains("ANTHROPIC_API_KEY"), "{error}");
    assert!(LlmConfig::from_lookup(lookup(&[("LLM_PROVIDER", "openai")])).is_err());
    // A local OpenAI-compatible server needs no key, and the data stays here.
    let local = LlmConfig::from_lookup(lookup(&[
        ("LLM_PROVIDER", "openai"),
        ("LLM_BASE_URL", "http://localhost:1234/v1"),
    ]))
    .unwrap();
    assert_eq!(local.privacy_note(), None);
    assert_eq!(LlmConfig::from_lookup(lookup(&[])).unwrap().privacy_note(), None);
}

#[test]
fn the_reasoning_effort_goes_to_openai_compatible_apis() {
    let llm = OpenAiCompatible::new("http://x/v1", "m", None).with_options("gemini", Some("low".into()));
    assert_eq!(llm.request_body(&[Message::user("q")])["reasoning_effort"], "low");
    let plain = OpenAiCompatible::new("http://x/v1", "m", None);
    assert!(
        plain
            .request_body(&[Message::user("q")])
            .get("reasoning_effort")
            .is_none()
    );
}

#[test]
fn the_anthropic_body_has_the_system_text_apart_and_cached() {
    let body = Anthropic::new("http://x/", "claude", None).request_body(&[
        Message::system("facts"),
        Message::user("q"),
        Message::assistant("a"),
        Message::user("q2"),
    ]);
    assert_eq!(body["model"], "claude");
    assert_eq!(body["max_tokens"], 8192);
    assert_eq!(body["system"][0]["text"], "facts");
    assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
    assert_eq!(body["messages"].as_array().unwrap().len(), 3);
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["messages"][1]["role"], "assistant");
}

#[test]
fn a_cut_answer_or_a_refusal_is_an_error() {
    let cut = json!({
        "stop_reason": "max_tokens",
        "content": [{"type": "text", "text": "SELECT ?x WHERE {"}],
        "usage": {"input_tokens": 10, "output_tokens": 8192}
    });
    let e = Anthropic::parse_response(&cut).unwrap_err().0;
    assert!(e.contains("limit of 8192 output tokens"), "{e}");
    let refusal = json!({
        "stop_reason": "refusal",
        "stop_details": {"type": "refusal", "category": "cyber"},
        "content": [],
        "usage": {"input_tokens": 10, "output_tokens": 0}
    });
    let e = Anthropic::parse_response(&refusal).unwrap_err().0;
    assert!(e.contains("refusal: cyber"), "{e}");
    let ok = json!({"stop_reason": "end_turn", "content": [{"type": "text", "text": "Hi"}], "usage": {}});
    assert_eq!(Anthropic::parse_response(&ok).unwrap().text, "Hi");
}

#[test]
fn we_read_the_anthropic_answer() {
    let json = json!({
        "content": [{"type": "thinking", "thinking": "hmm"}, {"type": "text", "text": " Hola "}],
        "usage": {"input_tokens": 10, "cache_read_input_tokens": 900, "output_tokens": 5}
    });
    let reply = Anthropic::parse_response(&json).unwrap();
    assert_eq!(reply.text, "Hola");
    assert_eq!(reply.usage.prompt_tokens, Some(910));
    assert_eq!(reply.usage.output_tokens, Some(5));
    assert_eq!(reply.usage.thinking_chars, 3);
    let error = json!({"type": "error", "error": {"type": "authentication_error", "message": "invalid x-api-key"}});
    assert!(
        Anthropic::parse_response(&error)
            .unwrap_err()
            .0
            .contains("invalid x-api-key")
    );
}

#[test]
fn we_find_the_error_message_in_all_forms() {
    assert_eq!(
        error_message(&json!({"error": "no model"})).as_deref(),
        Some("no model")
    );
    assert_eq!(
        error_message(&json!({"error": {"message": "bad key", "type": "authentication_error"}})).as_deref(),
        Some("bad key (authentication_error)")
    );
    // Gemini sends a list.
    let gemini = json!([{"error": {"code": 400, "message": "API key not valid.", "status": "INVALID_ARGUMENT"}}]);
    assert_eq!(
        error_message(&gemini).as_deref(),
        Some("API key not valid. (INVALID_ARGUMENT)")
    );
    assert!(
        OpenAiCompatible::parse_response(&gemini)
            .unwrap_err()
            .0
            .contains("API key not valid")
    );
    assert_eq!(error_message(&json!({"choices": []})), None);
}

#[test]
fn we_remember_which_variable_gave_the_key() {
    let config = LlmConfig::from_lookup(lookup(&[("LLM_PROVIDER", "gemini"), ("GOOGLE_API_KEY", "k")])).unwrap();
    assert_eq!(config.api_key_var.as_deref(), Some("GOOGLE_API_KEY"));
    assert_eq!(LlmConfig::from_lookup(lookup(&[])).unwrap().api_key_var, None);
}

#[test]
fn an_unknown_provider_is_an_error() {
    assert!(LlmConfig::from_lookup(lookup(&[("LLM_PROVIDER", "magic")])).is_err());
}

#[test]
fn the_ollama_body_has_the_messages_and_no_stream() {
    let body = Ollama::new("http://x/", "m").request_body(&[Message::system("s"), Message::user("q")]);
    assert_eq!(body["model"], "m");
    assert_eq!(body["stream"], false);
    assert_eq!(body["messages"][0]["role"], "system");
    assert_eq!(body["messages"][1]["content"], "q");
}

#[test]
fn we_read_the_ollama_answer() {
    let ok = json!({"message": {"role": "assistant", "content": "Hello"}});
    assert_eq!(Ollama::parse_response(&ok).unwrap().text, "Hello");
    let bad = json!({"error": "model not found"});
    assert!(Ollama::parse_response(&bad).unwrap_err().0.contains("model not found"));
}

#[test]
fn we_read_the_openai_answer() {
    let ok = json!({"choices": [{"message": {"role": "assistant", "content": "Hola"}}]});
    assert_eq!(OpenAiCompatible::parse_response(&ok).unwrap().text, "Hola");
    let bad = json!({"error": {"message": "invalid key"}});
    assert!(
        OpenAiCompatible::parse_response(&bad)
            .unwrap_err()
            .0
            .contains("invalid key")
    );
}

#[test]
fn the_openai_body_has_the_model() {
    let body = OpenAiCompatible::new("http://x/v1/", "gpt", None).request_body(&[Message::user("q")]);
    assert_eq!(body["model"], "gpt");
    assert_eq!(body["messages"][0]["role"], "user");
}

#[test]
fn we_read_the_ollama_numbers() {
    let json = json!({
        "message": {"content": "SELECT", "thinking": "Let me think."},
        "prompt_eval_count": 900, "eval_count": 50,
        "load_duration": 2_000_000_000u64, "prompt_eval_duration": 300_000_000u64, "eval_duration": 1_000_000_000u64
    });
    let usage = Ollama::parse_response(&json).unwrap().usage;
    assert_eq!(usage.prompt_tokens, Some(900));
    assert_eq!(usage.output_tokens, Some(50));
    assert_eq!(usage.load_ms, Some(2000));
    assert_eq!(usage.thinking_chars, 13);
    assert_eq!(
        usage.summary(),
        "load 2.00 s · prompt 900 tokens in 0.30 s · output 50 tokens in 1.00 s (50 tokens/s) · thinking 13 characters"
    );
}

#[test]
fn we_read_the_openai_numbers() {
    let json = json!({
        "choices": [{"message": {"content": "<think>hmm</think>Hola"}}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 3}
    });
    let reply = OpenAiCompatible::parse_response(&json).unwrap();
    assert_eq!(reply.text, "Hola");
    assert_eq!(
        reply.usage.summary(),
        "prompt 10 tokens · output 3 tokens · thinking 3 characters"
    );
}

#[test]
fn we_remove_the_thinking_text() {
    assert_eq!(split_thinking("<think>a b</think>\nAnswer"), ("Answer".to_string(), 3));
    assert_eq!(split_thinking("No thinking"), ("No thinking".to_string(), 0));
    assert_eq!(split_thinking("A <think>never closed"), ("A".to_string(), 12));
}

#[test]
fn a_warm_up_writes_only_one_token() {
    let body = Ollama::new("http://x", "m").warm_up_body(&[Message::user("q")]);
    assert_eq!(body["options"]["num_predict"], 1);
    assert_eq!(body["options"]["temperature"], 0);
}

#[test]
fn the_ollama_body_has_keep_alive_and_think() {
    let plain = Ollama::new("http://x", "m").request_body(&[]);
    assert_eq!(plain["keep_alive"], "30m");
    assert!(plain.get("think").is_none());
    let no_think = Ollama::new("http://x", "m")
        .with_options("1h", Some(false))
        .request_body(&[]);
    assert_eq!(no_think["think"], false);
    assert_eq!(no_think["keep_alive"], "1h");
}

#[test]
fn llm_think_off_stops_thinking() {
    let config = LlmConfig::from_lookup(lookup(&[("LLM_THINK", "off"), ("LLM_KEEP_ALIVE", "2h")])).unwrap();
    assert_eq!(config.think, Some(false));
    assert_eq!(config.keep_alive, "2h");
    assert_eq!(LlmConfig::from_lookup(lookup(&[])).unwrap().think, None);
}
