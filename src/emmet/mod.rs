//! A small, self-contained Emmet abbreviation engine used by the language
//! server: markup parsing/expansion plus CSS abbreviation expansion.

use std::collections::HashMap;

pub mod aliases;
pub mod css;
mod expand;
mod parser;
pub mod snippets;

pub use snippets::Registry;

/// Output profile controlling how tags are closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    /// HTML5: void elements are unclosed (`<br>`).
    Html,
    /// XHTML: void elements are self-closed (`<br />`).
    Xhtml,
    /// JSX: every empty element is self-closed (`<div />`).
    Jsx,
}

/// Which kind of abbreviation we are expanding.
#[derive(Debug, Clone, Copy)]
pub enum Syntax {
    Markup { profile: Profile },
    Css,
}

/// CSS output preferences (emmet.io's `stylesheet.*` options).
#[derive(Debug, Clone)]
pub struct CssOptions {
    /// Properties whose bare numbers get no unit.
    pub unitless: Vec<String>,
    /// Default unit for integer values (`px`).
    pub int_unit: String,
    /// Default unit for float values (`em`).
    pub float_unit: String,
    /// Short unit suffixes (`e` → `em`, `p` → `%`, …).
    pub unit_aliases: HashMap<String, String>,
    /// Globally available value keywords (`auto`, `inherit`, `unset`, `none`).
    pub keywords: Vec<String>,
}

impl Default for CssOptions {
    fn default() -> Self {
        CssOptions {
            unitless: ["z-index", "line-height", "opacity", "font-weight", "zoom", "flex", "flex-grow", "flex-shrink"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            int_unit: "px".into(),
            float_unit: "em".into(),
            unit_aliases: [("e", "em"), ("p", "%"), ("x", "ex"), ("r", "rem")]
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            keywords: ["auto", "inherit", "unset", "none"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        }
    }
}

/// Options for expansion.
#[derive(Debug, Clone)]
pub struct ExpandOptions {
    /// Indentation prefix of the line the abbreviation sits on.
    pub base_indent: String,
    /// One level of indentation (`\t` or spaces).
    pub unit: String,
    /// Enable BEM transform (`bem.enabled`).
    pub bem_enabled: bool,
    /// BEM element separator (`bem.element`, default `__`).
    pub bem_element: String,
    /// BEM modifier separator (`bem.modifier`, default `_`).
    pub bem_modifier: String,
    /// CSS preferences.
    pub css: CssOptions,
}

impl Default for ExpandOptions {
    fn default() -> Self {
        ExpandOptions {
            base_indent: String::new(),
            unit: "\t".to_string(),
            bem_enabled: false,
            bem_element: "__".to_string(),
            bem_modifier: "_".to_string(),
            css: CssOptions::default(),
        }
    }
}

impl ExpandOptions {
    pub fn new(base_indent: &str) -> Self {
        let unit = if base_indent.is_empty() || base_indent.contains('\t') {
            "\t".to_string()
        } else {
            "  ".to_string()
        };
        ExpandOptions {
            base_indent: base_indent.to_string(),
            unit,
            ..Default::default()
        }
    }
}

/// Expand an abbreviation.
///
/// - `snippet`: when true the result is an LSP snippet (fields `${n:…}` and a
///   `$0` cursor placeholder); when false it is plain text suitable for
///   programmatic use.
/// - `registry`: snippet data (built-in + user extensions).
/// - `wrap`: optional text to wrap into the abbreviation (emmet.io's
///   "wrap with abbreviation"); inserted at the `$#` marker or the final
///   cursor position.
pub fn expand(
    abbr: &str,
    syntax: Syntax,
    opts: &ExpandOptions,
    snippet: bool,
    registry: &Registry,
    wrap: Option<&str>,
) -> Option<String> {
    let abbr = abbr.trim();
    if abbr.is_empty() {
        return None;
    }

    match syntax {
        Syntax::Css => css::expand(abbr, snippet, registry, &opts.css),
        Syntax::Markup { profile } => {
            let items = match parser::parse(abbr) {
                Ok(items) => items,
                Err(_) => {
                    // Names that are not valid abbreviation syntax (e.g. `!`)
                    // may still be registry snippet keys.
                    let lower = abbr.to_ascii_lowercase();
                    if registry.markup_abbreviations.contains_key(&lower)
                        || registry.markup_snippets.contains_key(&lower)
                    {
                        vec![parser::Item::Elem(parser::Elem {
                            name: Some(abbr.to_string()),
                            ..Default::default()
                        })]
                    } else {
                        return None;
                    }
                }
            };
            // Multi-line wrap text distributes across a matching repetition
            // (`ul>li*2` + 2 lines → one line per <li>; an implicit repeater
            // `*` takes the line count).
            let (items, wrap) = match wrap {
                Some(text) if text.contains('\n') => {
                    let lines: Vec<String> = text
                        .split('\n')
                        .map(|l| l.trim_end_matches('\r').to_string())
                        .filter(|l| !l.trim().is_empty())
                        .collect();
                    if lines.len() < 2 {
                        (items, Some(text))
                    } else {
                        let (items, distributed) = expand::distribute_wrap(items, &lines);
                        if distributed {
                            (items, None)
                        } else {
                            (items, Some(text))
                        }
                    }
                }
                w => (items, w),
            };
            expand::Renderer::new(profile, opts, snippet, registry)
                .with_wrap(wrap)
                .render(&items)
        }
    }
}

/// Does this bare word look like an intentional Emmet markup abbreviation?
/// Used to avoid suggesting `<hello></hello>` for prose.
pub fn looks_like_markup_abbrev(abbr: &str, registry: &Registry) -> bool {
    let has_operator = abbr.chars().any(|c| {
        matches!(
            c,
            '>' | '+' | '^' | '(' | ')' | '{' | '}' | '[' | ']' | '*' | '$' | '@' | '#' | '.' | '/' | '!'
        )
    });
    if has_operator {
        return true;
    }
    let name = abbr.to_ascii_lowercase();
    if !name
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':'))
    {
        return false;
    }
    aliases::KNOWN_TAGS.contains(&name.as_str())
        || aliases::lorem_count(&name).is_some()
        || registry.markup_abbreviations.contains_key(&name)
        || registry.markup_snippets.contains_key(&name)
}

#[cfg(test)]
mod tests;
