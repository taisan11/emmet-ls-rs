//! Server configuration parsed from the LSP `initializationOptions` field.
//!
//! Follows the option names used by `@olrtg/emmet-language-server` (which in
//! turn follow VS Code's Emmet settings).

use std::collections::{HashMap, HashSet};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub struct Config {
    /// Maps an editor language ID to an Emmet syntax, e.g. `{ "elixir": "html" }`.
    pub include_languages: HashMap<String, String>,
    /// Disables completions for these editor language IDs.
    pub exclude_languages: HashSet<String>,
    /// `showExpandedAbbreviation`: `"always"` (default) or `"never"`.
    pub show_expanded_abbreviation: bool,
    /// `showAbbreviationSuggestions`: also suggest matching known snippets.
    pub show_abbreviation_suggestions: bool,
    /// `showSuggestionsAsSnippets`: mark items with `CompletionItemKind::SNIPPET`.
    pub show_suggestions_as_snippets: bool,
    /// Emmet preferences (subset affecting output).
    pub preferences: Preferences,
    /// `syntaxProfiles` overrides per syntax (merged with
    /// `syntaxProfiles.json` from `extensionsPath`).
    pub syntax_profiles: HashMap<String, SyntaxProfile>,
    /// `variables`: variable overrides for snippet expansion.
    pub variables: HashMap<String, String>,
    /// `extensionsPath`: directories with `snippets.json` /
    /// `syntaxProfiles.json` (relative paths resolve against the server's
    /// working directory).
    pub extensions_path: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Preferences {
    /// `outputSelfClosingTags`: always emit `<br />`-style tags.
    pub output_self_closing_tags: bool,
    /// `bem.enabled`: expand BEM short notation (`-e`, `_m`).
    pub bem_enabled: bool,
    /// `bem.element`: element separator (default `__`).
    pub bem_element: String,
    /// `bem.modifier`: modifier separator (default `_`).
    pub bem_modifier: String,
    /// `stylesheet.unitless`: properties whose bare numbers get no unit.
    pub css_unitless: Vec<String>,
    /// `stylesheet.intUnit`: default unit for integers (default `px`).
    pub css_int_unit: String,
    /// `stylesheet.floatUnit`: default unit for floats (default `em`).
    pub css_float_unit: String,
    /// `stylesheet.unitAliases`: short unit suffixes (`p` → `%`, …).
    pub css_unit_aliases: HashMap<String, String>,
    /// `stylesheet.keywords`: globally available value keywords.
    pub css_keywords: Vec<String>,
}

impl Default for Preferences {
    fn default() -> Self {
        let css = crate::emmet::CssOptions::default();
        Preferences {
            output_self_closing_tags: false,
            bem_enabled: false,
            bem_element: "__".into(),
            bem_modifier: "_".into(),
            css_unitless: css.unitless,
            css_int_unit: css.int_unit,
            css_float_unit: css.float_unit,
            css_unit_aliases: css.unit_aliases,
            css_keywords: css.keywords,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SyntaxProfile {
    /// `"html"` (`<br>`), `"xhtml"` (`<br />`), `"jsx"` (`<div />`).
    pub self_closing_style: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            include_languages: HashMap::new(),
            exclude_languages: HashSet::new(),
            show_expanded_abbreviation: true,
            show_abbreviation_suggestions: false,
            show_suggestions_as_snippets: false,
            preferences: Preferences::default(),
            syntax_profiles: HashMap::new(),
            variables: HashMap::new(),
            extensions_path: Vec::new(),
        }
    }
}

impl Config {
    /// Parse from the raw `initializationOptions` JSON value.
    pub fn from_json(value: Option<serde_json::Value>) -> Config {
        let Some(v) = value else {
            return Config::default();
        };
        let raw: RawConfig = serde_json::from_value(v).unwrap_or_default();
        let prefs_json = raw.preferences.as_ref();
        let str_list = |key: &str| -> Option<Vec<String>> {
            prefs_json?
                .get(key)?
                .as_array()
                .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
        };
        let str_val = |key: &str| -> Option<String> {
            prefs_json?.get(key)?.as_str().map(String::from)
        };
        let bool_val = |key: &str| -> Option<bool> { prefs_json?.get(key)?.as_bool() };
        let defaults = Preferences::default();
        let preferences = Preferences {
            output_self_closing_tags: bool_val("outputSelfClosingTags").unwrap_or(false),
            bem_enabled: bool_val("bem.enabled").unwrap_or(defaults.bem_enabled),
            bem_element: str_val("bem.element").unwrap_or(defaults.bem_element),
            bem_modifier: str_val("bem.modifier").unwrap_or(defaults.bem_modifier),
            css_unitless: str_list("stylesheet.unitless").unwrap_or(defaults.css_unitless),
            css_int_unit: str_val("stylesheet.intUnit").unwrap_or(defaults.css_int_unit),
            css_float_unit: str_val("stylesheet.floatUnit").unwrap_or(defaults.css_float_unit),
            css_unit_aliases: prefs_json
                .and_then(|p| p.get("stylesheet.unitAliases"))
                .and_then(|v| v.as_object())
                .map(|o| {
                    o.iter()
                        .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect()
                })
                .unwrap_or(defaults.css_unit_aliases),
            css_keywords: str_list("stylesheet.keywords").unwrap_or(defaults.css_keywords),
        };
        Config {
            include_languages: raw.include_languages.unwrap_or_default(),
            exclude_languages: raw.exclude_languages.unwrap_or_default().into_iter().collect(),
            show_expanded_abbreviation: !matches!(
                raw.show_expanded_abbreviation.as_deref(),
                Some("never")
            ),
            show_abbreviation_suggestions: raw.show_abbreviation_suggestions.unwrap_or(false),
            show_suggestions_as_snippets: raw.show_suggestions_as_snippets.unwrap_or(false),
            preferences,
            syntax_profiles: raw.syntax_profiles.unwrap_or_default(),
            variables: raw.variables.unwrap_or_default(),
            extensions_path: raw.extensions_path.unwrap_or_default(),
        }
    }

    /// Build expansion options (base indentation + preferences).
    pub fn expand_options(&self, base_indent: &str) -> crate::emmet::ExpandOptions {
        let mut o = crate::emmet::ExpandOptions::new(base_indent);
        o.bem_enabled = self.preferences.bem_enabled;
        o.bem_element = self.preferences.bem_element.clone();
        o.bem_modifier = self.preferences.bem_modifier.clone();
        o.css = crate::emmet::CssOptions {
            unitless: self.preferences.css_unitless.clone(),
            int_unit: self.preferences.css_int_unit.clone(),
            float_unit: self.preferences.css_float_unit.clone(),
            unit_aliases: self.preferences.css_unit_aliases.clone(),
            keywords: self.preferences.css_keywords.clone(),
        };
        o
    }

    /// The output profile for a markup syntax name.
    pub fn profile_for(&self, syntax: &str) -> crate::emmet::Profile {
        if let Some(style) = self
            .syntax_profiles
            .get(syntax)
            .and_then(|p| p.self_closing_style.as_deref())
        {
            return style_for(style);
        }
        if self.preferences.output_self_closing_tags {
            return crate::emmet::Profile::Xhtml;
        }
        default_profile_for(syntax)
    }
}

fn style_for(style: &str) -> crate::emmet::Profile {
    match style {
        "xhtml" | "xml" => crate::emmet::Profile::Xhtml,
        "jsx" | "react" => crate::emmet::Profile::Jsx,
        _ => crate::emmet::Profile::Html,
    }
}

fn default_profile_for(syntax: &str) -> crate::emmet::Profile {
    match syntax {
        "jsx" | "tsx" | "javascriptreact" | "typescriptreact" | "vue" | "svelte" | "astro" => {
            crate::emmet::Profile::Jsx
        }
        "xhtml" => crate::emmet::Profile::Xhtml,
        _ => crate::emmet::Profile::Html,
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct RawConfig {
    include_languages: Option<HashMap<String, String>>,
    exclude_languages: Option<Vec<String>>,
    show_abbreviation_suggestions: Option<bool>,
    show_expanded_abbreviation: Option<String>,
    show_suggestions_as_snippets: Option<bool>,
    preferences: Option<serde_json::Value>,
    syntax_profiles: Option<HashMap<String, SyntaxProfile>>,
    variables: Option<HashMap<String, String>>,
    extensions_path: Option<Vec<String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_enable_expanded_abbreviation() {
        // Missing `initializationOptions` must behave like `{}` (not like a
        // zeroed `Config`), otherwise no completions are returned at all.
        let missing = Config::from_json(None);
        let empty = Config::from_json(Some(serde_json::json!({})));
        assert!(missing.show_expanded_abbreviation);
        assert!(empty.show_expanded_abbreviation);
        assert_eq!(
            missing.preferences.css_int_unit,
            empty.preferences.css_int_unit
        );
    }

    #[test]
    fn show_expanded_abbreviation_option() {
        let never = Config::from_json(Some(
            serde_json::json!({ "showExpandedAbbreviation": "never" }),
        ));
        assert!(!never.show_expanded_abbreviation);
        let always = Config::from_json(Some(
            serde_json::json!({ "showExpandedAbbreviation": "always" }),
        ));
        assert!(always.show_expanded_abbreviation);
    }
}
