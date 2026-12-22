//! The chat page and the compare page.

use super::*;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/chat", get(chat_page).post(ask))
        .route("/chat/reset", post(reset_chat))
        .route("/compare", get(compare_page))
        .route("/compare/ask", post(compare_ask))
}

async fn chat_page(State(app): State<AppState>, lang: Lang) -> Html<String> {
    let turns = app.turns.lock().await.clone();
    let error = app.chat_error.lock().await.take();
    Html(html::chat(lang, &turns, &app.model_options(), error.as_deref()))
}

#[derive(Deserialize)]
struct AskForm {
    question: String,
    #[serde(default)]
    mode: String,
    /// "1" to check the facts of the answer (the grounding phase).
    #[serde(default)]
    ground: String,
    /// The key of the LLM. Empty for the default LLM.
    #[serde(default)]
    model: String,
}

async fn ask(State(app): State<AppState>, Form(form): Form<AskForm>) -> Redirect {
    let question = form.question.trim();
    if !question.is_empty() {
        // We do not keep the lock while the LLM works.
        let history = app.turns.lock().await.clone();
        let mode = Mode::from_key(&form.mode);
        match app
            .engine_for(&form.model)
            .ask_grounded(&history, question, mode, form.ground == "1")
            .await
        {
            Ok(turn) => app.turns.lock().await.push(turn),
            Err(e) => *app.chat_error.lock().await = Some(e.to_string()),
        }
    }
    Redirect::to("/chat")
}

async fn compare_page(State(app): State<AppState>, lang: Lang) -> Html<String> {
    Html(html::compare(lang, &app.model_options()))
}

/// Answer one question of the compare page. It has no history and it does not change the chat.
/// An error is short text, because the page shows it inside a panel.
async fn compare_ask(State(app): State<AppState>, lang: Lang, Form(form): Form<AskForm>) -> Response {
    let question = form.question.trim();
    if question.is_empty() {
        return (StatusCode::BAD_REQUEST, tr_dynamic(lang, "Write a question first.")).into_response();
    }
    let mode = Mode::from_key(&form.mode);
    match app
        .engine_for(&form.model)
        .ask_grounded(&[], question, mode, form.ground == "1")
        .await
    {
        Ok(turn) => Html(html::answer_block(lang, &turn)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, tr_dynamic(lang, &e.0)).into_response(),
    }
}

async fn reset_chat(State(app): State<AppState>) -> Redirect {
    app.turns.lock().await.clear();
    Redirect::to("/chat")
}
