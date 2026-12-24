//! The language server: request/notification handlers built on async-lsp's
//! `Router` (builder API).

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::path::PathBuf;
use std::sync::OnceLock;

use async_lsp::lsp_types::{self as lsp, notification, request};
use async_lsp::router::Router;
use lsp::{
    CompletionItem, CompletionItemKind, CompletionList, CompletionOptions, CompletionParams,
    Documentation, InsertTextFormat, ServerInfo, TextDocumentContentChangeEvent,
    TextDocumentSyncCapability, TextDocumentSyncKind, TextEdit, Url,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::abbreviation;
use crate::config::{Config, SyntaxProfile};
use crate::documents::{self, Document, Documents};
use crate::emmet::{self, ExpandOptions, Registry, Syntax};

/// Is stderr logging enabled (`EMMET_LS_LOG` set)?
fn logging_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("EMMET_LS_LOG").is_ok())
}

fn warn(msg: &str) {
    if logging_enabled() {
        eprintln!("[emmet-ls-rs] {msg}");
    }
}

/// Trigger characters, mirroring `@olrtg/emmet-language-server`.
const TRIGGER_CHARS: &[&str] = &[
    "!", ":", ">", "+", "^", "*", ")", ".", "]", "@", "}", "/",
    "a","b","c","d","e","f","g","h","i","j","k","l","m","n","o","p","q","r","s","t","u","v","w","x","y","z",
    "0","1","2","3","4","5","6","7","8","9",
];

/// Custom request: expand an abbreviation programmatically (used by editor
/// plugins, e.g. for "wrap with abbreviation"). Mirrors the request of the
/// same name in `@olrtg/emmet-language-server`.
pub struct ExpandAbbreviationRequest;

impl lsp::request::Request for ExpandAbbreviationRequest {
    const METHOD: &'static str = "emmet/expandAbbreviation";
    type Params = ExpandAbbreviationParams;
    type Result = Option<String>;
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExpandAbbreviationParams {
    pub abbreviation: String,
    pub language: String,
    #[serde(default)]
    pub options: Option<Value>,
}

/// Raw `textDocument/didOpen` notification: params are kept as a JSON tree so
/// the (potentially large) document text can be *moved* into the document
/// store instead of copied.
struct RawDidOpen;
impl lsp::notification::Notification for RawDidOpen {
    const METHOD: &'static str = notification::DidOpenTextDocument::METHOD;
    type Params = Value;
}

/// Raw `textDocument/didChange` notification: same string-stealing trick.
struct RawDidChange;
impl lsp::notification::Notification for RawDidChange {
    const METHOD: &'static str = notification::DidChangeTextDocument::METHOD;
    type Params = Value;
}

/// Steal a string out of a JSON tree (leaves an empty string behind).
fn steal_str(v: Option<&mut Value>) -> Option<String> {
    match v {
        Some(Value::String(s)) => Some(std::mem::take(s)),
        _ => None,
    }
}

pub struct Backend {
    documents: Documents,
    config: Config,
    /// Built once, at `initialize` (empty before that: no requests are
    /// served before initialization anyway).
    registry: Registry,
}

pub fn new_router() -> Router<Backend> {
    let mut router = Router::new(Backend {
        documents: Documents::default(),
        config: Config::default(),
        registry: Registry::default(),
    });

    router
        .request::<request::Initialize, _>(|state, params| {
            state.config = Config::from_json(params.initialization_options);
            state.registry = state.load_registry();
            let result = initialize_result();
            async move { Ok(result) }
        })
        .request::<request::Shutdown, _>(|_, ()| async move { Ok(()) })
        .request::<request::Completion, _>(|state, params| {
            let result = state.completion(params);
            async move { Ok(result) }
        })
        .request::<ExpandAbbreviationRequest, _>(|state, params| {
            let result = state.expand_abbreviation(params);
            async move { Ok(result) }
        })
        .notification::<notification::Initialized>(|_, _| ControlFlow::Continue(()))
        .notification::<RawDidOpen>(|st, mut v| {
            if let Some(td) = v.get_mut("textDocument").and_then(Value::as_object_mut) {
                let uri = td
                    .get("uri")
                    .and_then(Value::as_str)
                    .and_then(|s| Url::parse(s).ok());
                let language_id = td
                    .get("languageId")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let version = td.get("version").and_then(Value::as_i64).unwrap_or_default() as i32;
                let text = steal_str(td.get_mut("text")).unwrap_or_default();
                if let Some(uri) = uri {
                    st.documents.did_open_parts(uri, language_id, version, text);
                }
            }
            ControlFlow::Continue(())
        })
        .notification::<RawDidChange>(|st, mut v| {
            let uri = v
                .get("textDocument")
                .and_then(|td| td.get("uri"))
                .and_then(Value::as_str)
                .and_then(|s| Url::parse(s).ok());
            let version = v
                .get("textDocument")
                .and_then(|td| td.get("version"))
                .and_then(Value::as_i64)
                .unwrap_or_default() as i32;
            let mut changes: Vec<TextDocumentContentChangeEvent> = Vec::new();
            if let Some(arr) = v.get_mut("contentChanges").and_then(Value::as_array_mut) {
                for change in arr {
                    let range = change
                        .get("range")
                        .cloned()
                        .and_then(|r| serde_json::from_value(r).ok());
                    let text = steal_str(change.get_mut("text")).unwrap_or_default();
                    changes.push(TextDocumentContentChangeEvent {
                        range,
                        range_length: None,
                        text,
                    });
                }
            }
            if let Some(uri) = uri {
                st.documents.did_change_parts(uri, version, changes);
            }
            ControlFlow::Continue(())
        })
        .notification::<notification::DidCloseTextDocument>(|st, p| {
            st.documents.did_close(p);
            ControlFlow::Continue(())
        })
        .notification::<notification::DidChangeConfiguration>(|_, _| ControlFlow::Continue(()));

    router
}

fn initialize_result() -> lsp::InitializeResult {
    lsp::InitializeResult {
        capabilities: lsp::ServerCapabilities {
            text_document_sync: Some(TextDocumentSyncCapability::Kind(
                TextDocumentSyncKind::INCREMENTAL,
            )),
            completion_provider: Some(CompletionOptions {
                trigger_characters: Some(TRIGGER_CHARS.iter().map(|s| s.to_string()).collect()),
                resolve_provider: Some(false),
                ..Default::default()
            }),
            ..Default::default()
        },
        server_info: Some(ServerInfo {
            name: "emmet-ls-rs".to_string(),
            version: Some(env!("CARGO_PKG_VERSION").to_string()),
        }),
    }
}

/// The Emmet syntax name for an editor language id.
fn syntax_name_for(language_id: &str) -> String {
    match language_id {
        "css" | "scss" | "sass" | "less" | "postcss" | "stylus"
        | "javascriptreact" | "typescriptreact" | "jsx" | "tsx" | "vue" | "svelte" | "astro"
        | "xhtml" => language_id.to_string(),
        _ => "html".to_string(),
    }
}

fn is_css_syntax(name: &str) -> bool {
    matches!(name, "css" | "scss" | "sass" | "less" | "postcss" | "stylus")
}

impl Backend {
    /// Build the snippet registry: built-in data + `extensionsPath`
    /// (`snippets.json`, `syntaxProfiles.json`) + `variables`.
    fn load_registry(&mut self) -> Registry {
        let mut registry = Registry::builtin();
        for dir in self.config.extensions_path.clone() {
            let path = PathBuf::from(&dir);
            let dir = if path.is_absolute() {
                path
            } else {
                std::env::current_dir().unwrap_or_default().join(path)
            };
            // syntaxProfiles.json (settings take precedence over the file).
            match std::fs::read_to_string(dir.join("syntaxProfiles.json")) {
                Ok(text) => match serde_json::from_str::<HashMap<String, SyntaxProfile>>(&text) {
                    Ok(profiles) => {
                        for (k, v) in profiles {
                            self.config.syntax_profiles.entry(k).or_insert(v);
                        }
                    }
                    Err(e) => warn(&format!("invalid syntaxProfiles.json in {}: {e}", dir.display())),
                },
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    warn(&format!("cannot read {}: {e}", dir.join("syntaxProfiles.json").display()))
                }
                Err(_) => {}
            }
            // snippets.json
            match std::fs::read_to_string(dir.join("snippets.json")) {
                Ok(text) => match serde_json::from_str::<Value>(&text) {
                    Ok(json) => {
                        if let Err(e) = registry.merge_user_json(&json) {
                            warn(&format!("invalid snippets.json in {}: {e}", dir.display()));
                        }
                    }
                    Err(e) => warn(&format!("invalid JSON in {}: {e}", dir.join("snippets.json").display())),
                },
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    warn(&format!("cannot read {}: {e}", dir.join("snippets.json").display()))
                }
                Err(_) => {}
            }
        }
        for (k, v) in &self.config.variables {
            registry.variables.insert(k.clone(), v.clone());
        }
        registry
    }

    fn syntax_at(&self, doc: &Document, offset: usize) -> Option<Syntax> {
        let language_id = doc.language_id.as_str();
        if self.config.exclude_languages.contains(language_id) {
            return None;
        }
        // Inside a <style> block we expand CSS abbreviations.
        if doc.inside_style(offset) {
            return Some(Syntax::Css);
        }
        let name = self
            .config
            .include_languages
            .get(language_id)
            .cloned()
            .unwrap_or_else(|| syntax_name_for(language_id));
        self.syntax_from_name(&name)
    }

    fn syntax_from_name(&self, name: &str) -> Option<Syntax> {
        if is_css_syntax(name) {
            Some(Syntax::Css)
        } else {
            Some(Syntax::Markup {
                profile: self.config.profile_for(name),
            })
        }
    }

    fn completion(&self, params: CompletionParams) -> Option<lsp::CompletionResponse> {
        let uri = params.text_document_position.text_document.uri;
        let doc = self.documents.get(&uri)?;
        let offset = doc.offset_at(params.text_document_position.position);
        let syntax = self.syntax_at(doc, offset)?;

        // No completions inside a tag being typed.
        if matches!(syntax, Syntax::Markup { .. }) && documents::inside_tag(&doc.text, offset) {
            return None;
        }

        let (line_start, line_end) = doc.line_bounds(offset);
        let line = &doc.text[line_start..line_end];
        let extracted = abbreviation::extract(line, offset - line_start, syntax)?;
        let abbr = extracted.abbreviation;
        let abbr_start = line_start + extracted.start;
        let abbr_end = line_start + extracted.end;

        // Completion snippets use relative indentation; the editor applies the
        // current line's indentation itself (matching emmet-language-server).
        let opts = self.config.expand_options("");

        let range = lsp::Range {
            start: doc.position_at(abbr_start),
            end: doc.position_at(abbr_end),
        };
        let kind = if self.config.show_suggestions_as_snippets {
            CompletionItemKind::SNIPPET
        } else {
            CompletionItemKind::TEXT
        };

        let mut items: Vec<CompletionItem> = Vec::new();

        if self.config.show_expanded_abbreviation {
            if matches!(syntax, Syntax::Markup { .. })
                && !emmet::looks_like_markup_abbrev(&abbr, &self.registry)
            {
                // Not a valid markup abbreviation; only suggestions below.
            } else if let Some(snippet) =
                emmet::expand(&abbr, syntax, &opts, true, &self.registry, None)
            {
                let plain =
                    emmet::expand(&abbr, syntax, &opts, false, &self.registry, None)
                        .unwrap_or_default();
                items.push(completion_item(&abbr, &snippet, &plain, kind, range));
            }

            match syntax {
                Syntax::Markup { .. } => {
                    items.extend(self.markup_suggestions(&abbr, syntax, &opts, range, kind))
                }
                Syntax::Css if self.config.show_abbreviation_suggestions => {
                    items.extend(self.css_suggestions(&abbr, &opts, range, kind))
                }
                Syntax::Css => {}
            }
        }

        Some(lsp::CompletionResponse::List(CompletionList {
            is_incomplete: false,
            items,
        }))
    }

    fn markup_suggestions(
        &self,
        abbr: &str,
        syntax: Syntax,
        opts: &ExpandOptions,
        range: lsp::Range,
        kind: CompletionItemKind,
    ) -> Vec<CompletionItem> {
        let prefix = suggestion_prefix(abbr);
        if prefix.is_empty() {
            return Vec::new();
        }
        let lower_prefix = prefix.to_ascii_lowercase();
        let mut items = Vec::new();
        let mut seen: Vec<String> = Vec::new();

        let mut add = |key: &str| {
            if !key.starts_with(&lower_prefix) || key == lower_prefix || seen.iter().any(|s| s == key)
            {
                return;
            }
            let suffix = &key[prefix.len()..];
            let current = format!("{abbr}{suffix}");
            let Some(snippet) = emmet::expand(&current, syntax, opts, true, &self.registry, None)
            else {
                return;
            };
            let plain = emmet::expand(&current, syntax, opts, false, &self.registry, None)
                .unwrap_or_default();
            let label = format!("{prefix}{suffix}");
            seen.push(key.to_string());
            items.push(completion_item(&label, &snippet, &plain, kind, range));
        };

        // Common HTML tags are always suggested (like emmet-helper).
        for key in emmet::aliases::COMMON_TAGS {
            add(key);
        }

        // Matching snippet aliases are only shown with
        // `showAbbreviationSuggestions`.
        if self.config.show_abbreviation_suggestions {
            for key in self.registry.markup_keys() {
                if emmet::aliases::COMMON_TAGS.contains(&key) {
                    continue;
                }
                add(key);
            }
        }

        items.truncate(25);
        items
    }

    fn css_suggestions(
        &self,
        abbr: &str,
        opts: &ExpandOptions,
        range: lsp::Range,
        kind: CompletionItemKind,
    ) -> Vec<CompletionItem> {
        if abbr.len() < 2 {
            return Vec::new();
        }
        emmet::css::suggestions(abbr, true, &self.registry, &opts.css)
            .into_iter()
            .map(|(key, snippet)| {
                let plain = emmet::css::expand(&key, false, &self.registry, &opts.css)
                    .unwrap_or_default();
                completion_item(&key, &snippet, &plain, kind, range)
            })
            .take(25)
            .collect()
    }

    fn expand_abbreviation(&self, params: ExpandAbbreviationParams) -> Option<String> {
        if self.config.exclude_languages.contains(&params.language) {
            return None;
        }
        let mut syntax_name = self
            .config
            .include_languages
            .get(&params.language)
            .cloned()
            .unwrap_or_else(|| syntax_name_for(&params.language));
        let mut opts = self.config.expand_options("");
        let mut snippet = false;
        let mut wrap: Option<String> = None;
        if let Some(o) = &params.options {
            if let Some(s) = o.get("syntax").and_then(Value::as_str) {
                syntax_name = s.to_string();
            }
            if let Some(indent) = o.get("indent").and_then(Value::as_str) {
                opts = self.config.expand_options(indent);
            }
            // Keep LSP snippet placeholders (`${1:…}`, `$0`) in the result.
            if let Some(b) = o.get("snippet").and_then(Value::as_bool) {
                snippet = b;
            }
            // Text to wrap into the abbreviation (nvim-emmet's
            // "wrap with abbreviation").
            if let Some(t) = o.get("text").and_then(Value::as_str) {
                wrap = Some(t.to_string());
            }
        }
        let syntax = self.syntax_from_name(&syntax_name)?;
        emmet::expand(
            &params.abbreviation,
            syntax,
            &opts,
            snippet,
            &self.registry,
            wrap.as_deref(),
        )
    }
}

/// The part of the abbreviation tag suggestions are matched against: the
/// trailing tag after `>` / `+` (e.g. `div>d` → `d`), or the whole
/// abbreviation otherwise.
fn suggestion_prefix(abbr: &str) -> &str {
    if let Some(i) = abbr.rfind(['>', '+']) {
        let suffix = &abbr[i + 1..];
        if !suffix.is_empty()
            && suffix
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '-'))
        {
            return suffix;
        }
    }
    abbr
}

fn completion_item(
    label: &str,
    snippet: &str,
    plain: &str,
    kind: CompletionItemKind,
    range: lsp::Range,
) -> CompletionItem {
    CompletionItem {
        label: label.to_string(),
        kind: Some(kind),
        detail: Some("Emmet abbreviation".to_string()),
        documentation: Some(Documentation::String(plain.to_string())),
        filter_text: Some(label.to_string()),
        insert_text_format: Some(InsertTextFormat::SNIPPET),
        text_edit: Some(
            TextEdit {
                range,
                new_text: snippet.to_string(),
            }
            .into(),
        ),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn backend(text: &str) -> Backend {
        let mut documents = Documents::default();
        documents.did_open_parts(
            Url::parse("file:///tmp/test.html").unwrap(),
            "html".to_string(),
            1,
            text.to_string(),
        );
        Backend {
            documents,
            config: Config::default(),
            registry: Registry::builtin(),
        }
    }

    fn complete(backend: &Backend, line: u32, character: u32) -> Vec<CompletionItem> {
        let params: CompletionParams = serde_json::from_value(json!({
            "textDocument": { "uri": "file:///tmp/test.html" },
            "position": { "line": line, "character": character }
        }))
        .unwrap();
        match backend.completion(params).unwrap() {
            lsp::CompletionResponse::List(list) => list.items,
            lsp::CompletionResponse::Array(items) => items,
        }
    }

    #[test]
    fn suggests_common_html_tags() {
        let b = backend("d");
        let items = complete(&b, 0, 1);
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert!(labels.contains(&"div"), "{labels:?}");
        assert!(!labels.contains(&"doc"), "{labels:?}");
    }

    #[test]
    fn abbreviation_suggestions_are_opt_in() {
        let mut b = backend("d");
        b.config.show_abbreviation_suggestions = true;
        let items = complete(&b, 0, 1);
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert!(labels.contains(&"doc"), "{labels:?}");
    }

    #[test]
    fn completion_snippets_use_relative_indentation() {
        let b = backend("    div>p");
        let items = complete(&b, 0, 9);
        let lsp::CompletionTextEdit::Edit(edit) = items[0].text_edit.clone().unwrap() else {
            panic!("expected a plain text edit");
        };
        assert_eq!(edit.new_text, "<div>\n\t<p>$0</p>\n</div>");
    }

    #[test]
    fn suggestion_prefix_uses_trailing_tag() {
        assert_eq!(suggestion_prefix("d"), "d");
        assert_eq!(suggestion_prefix("div>d"), "d");
        assert_eq!(suggestion_prefix("ul>li.x"), "ul>li.x");
        assert_eq!(suggestion_prefix("div>"), "div>");
    }
}
