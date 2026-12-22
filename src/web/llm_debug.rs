//! The debug page: it sends one test request to an LLM and shows all the details.

use super::*;

pub(super) fn routes() -> Router<AppState> {
    Router::new().route("/debug", get(debug_page).post(debug_send))
}

#[derive(Deserialize)]
struct ModelQuery {
    #[serde(default)]
    model: String,
}

/// The settings of a model for the debug page: the chosen model, or the main model.
/// Apps with fake LLMs have no settings.
pub(super) fn debug_config<'a>(app: &'a App, key: &str) -> Option<&'a LlmConfig> {
    app.models
        .get(key)
        .and_then(|m| m.config.as_ref())
        .or(app.models.main().config.as_ref())
}

async fn debug_page(State(app): State<AppState>, lang: Lang, Query(q): Query<ModelQuery>) -> Html<String> {
    Html(html::debug(
        lang,
        &app.model_options(),
        debug_config(&app, &q.model),
        None,
    ))
}

#[derive(Deserialize)]
struct DebugForm {
    #[serde(default)]
    action: String,
    #[serde(default)]
    question: String,
    #[serde(default)]
    model: String,
}

/// Send one request to the LLM API and show all the details, but not the key.
async fn debug_send(State(app): State<AppState>, lang: Lang, Form(form): Form<DebugForm>) -> Html<String> {
    let Some(config) = debug_config(&app, &form.model) else {
        return Html(html::debug(lang, &app.model_options(), None, None));
    };
    let action = if form.action == "models" {
        Action::Models
    } else {
        Action::Chat
    };
    let question = match form.question.trim() {
        "" => "Say hello in one short sentence.",
        q => q,
    };
    let call = debug::api_call(config, action, question);
    let result = debug::send(config, action, &call).await;
    Html(html::debug(
        lang,
        &app.model_options(),
        Some(config),
        Some((question, &call, &result)),
    ))
}
