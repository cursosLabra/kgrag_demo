//! The debug page: the LLM settings, a test request and its answer. It never shows the key.

use super::*;

/// The debug page: the LLM settings, a test request and its answer. It never shows the key.
pub fn debug(
    lang: Lang,
    models: &[ModelOption],
    config: Option<&LlmConfig>,
    sent: Option<(&str, &ApiCall, &ApiResult)>,
) -> String {
    let t = |s: &'static str| tr(lang, s);
    let Some(config) = config else {
        return page(
            lang,
            t("Test the LLM settings"),
            &format!(
                r#"<h1>{}</h1><div class="card"><p>{}</p></div>"#,
                t("Test the LLM settings"),
                t("The debug page needs the LLM settings of the server.")
            ),
        );
    };
    let key = debug::key_info(config);
    let key_text = match (&config.api_key, &key.variable) {
        (None, _) => t("not set").to_string(),
        (Some(_), variable) => trf(
            lang,
            "set: {n} characters, from the variable {var}. The page never shows the key.",
            &[
                ("n", &key.chars.to_string()),
                ("var", variable.as_deref().unwrap_or("?")),
            ],
        ),
    };
    let warnings: String = key
        .warnings
        .iter()
        .map(|w| format!(r#"<p class="error">{}</p>"#, tr(lang, w)))
        .collect();
    let row = |name: &str, value: &str| format!("<tr><th>{name}</th><td>{value}</td></tr>");
    let settings = [
        row("LLM_PROVIDER", &esc(config.provider.key())),
        row("LLM_BASE_URL", &format!("<code>{}</code>", esc(&config.base_url))),
        row("LLM_MODEL", &format!("<code>{}</code>", esc(&config.model))),
        row(
            t("Chat endpoint"),
            &format!("<code>{}</code>", esc(&debug::chat_url(config))),
        ),
        row(t("API key"), &esc(&key_text)),
        row(
            "LLM_REASONING_EFFORT",
            &esc(config.reasoning_effort.as_deref().unwrap_or("-")),
        ),
    ]
    .concat();
    let question = sent.map(|(q, _, _)| q).unwrap_or("Say hello in one short sentence.");
    let mut result = String::new();
    if let Some((_, call, answer)) = sent {
        let headers: String = call
            .headers
            .iter()
            .map(|(n, v)| format!("{}: {}\n", esc(n), esc(v)))
            .collect();
        let body = call
            .body
            .as_ref()
            .map(|b| serde_json::to_string_pretty(b).unwrap_or_default())
            .unwrap_or_default();
        let outcome = match &answer.outcome {
            Ok(text) => format!(
                r#"<p class="v-ok verdict">{}</p><pre>{}</pre>"#,
                t("It works."),
                esc(text)
            ),
            Err(e) => format!(r#"<p class="error"><b>{}</b> {}</p>"#, t("It failed:"), esc(e)),
        };
        result = format!(
            r#"<div class="card"><h2>{result_t}</h2>{outcome}</div>
<div class="card"><h2>{request_t}</h2>
<pre>{method} {url}
{headers}
{body}</pre>
<h2>{curl_t}</h2><p class="muted">{curl_hint}</p><pre>{curl}</pre>
<h2>{nu_t}</h2><pre>{nu}</pre></div>
<div class="card"><h2>{response_t}</h2>
<p>{status_t}: <b>{status}</b>. {time_t}: {time}. Content-Type: {ctype}</p>
<pre>{response}</pre></div>"#,
            result_t = t("Result"),
            request_t = t("Request"),
            method = call.method,
            url = esc(&call.url),
            body = esc(&body),
            curl_t = t("The same request with curl (Bash)"),
            curl_hint =
                t("The command reads the key from the environment variable. Run it in the same shell as the server."),
            curl = esc(&debug::curl_command(config, call)),
            nu_t = t("The same request in Nushell"),
            nu = esc(&debug::nushell_command(config, call)),
            response_t = t("Response"),
            status_t = t("HTTP status"),
            status = esc(answer.status.as_deref().unwrap_or(t("no connection"))),
            time_t = t("Time"),
            time = seconds(answer.ms),
            ctype = esc(answer.content_type.as_deref().unwrap_or("-")),
            response = esc(&answer.body),
        );
    }
    page(
        lang,
        t("Test the LLM settings"),
        &format!(
            r#"<h1>{title}</h1>
{chooser}
<div class="card"><h2>{settings_t}</h2>
<div class="scroll"><table>{settings}</table></div>{warnings}
<p class="muted">{restart}</p></div>
<div class="card"><form method="post" action="/debug"><input type="hidden" name="model" value="{model_key}">
<p><label>{question_t}<br><input name="question" value="{question}" style="width:100%"></label></p>
<p class="row"><button name="action" value="chat">{send}</button>
<button class="plain" name="action" value="models">{models}</button></p>
<p class="muted">{note}</p></form></div>
{result}"#,
            title = t("Test the LLM settings"),
            chooser = if models.len() > 1 {
                format!(
                    r#"<form class="row card" method="get" action="/debug"><label>LLM {}</label><button class="plain">{}</button></form>{}"#,
                    model_select(lang, "model", "model", models, &config.key()),
                    t("Show"),
                    model_errors(lang, models)
                )
            } else {
                String::new()
            },
            model_key = esc(&config.key()),
            settings_t = t("Settings"),
            restart = t("The settings come from environment variables. Change them and start the server again."),
            question_t = t("Test question"),
            question = esc(question),
            send = t("Send a test question"),
            models = t("List the models"),
            note = t("The test sends only your question. It sends no class data. A cloud API can charge for it."),
        ),
    )
}
