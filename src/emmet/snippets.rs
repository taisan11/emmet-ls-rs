//! Snippet registry: emmet.io's default snippet data (compiled into static
//! tables at build time by `build.rs`) plus user extensions
//! (`extensionsPath` → `snippets.json`) and variables.
//!
//! The built-in data lives in read-only memory as sorted `(key, value)`
//! tables: lookups are binary searches with no runtime JSON parsing and no
//! heap allocation. User entries are stored in hash maps layered on top.

use std::collections::HashMap;
use serde_json::Value;

// `VARIABLES`, `MARKUP_ABBREVIATIONS`, `CSS_SNIPPETS`, `CSS_PROPERTIES`,
// `CSS_PROPERTY_NAMES` — generated from `src/emmet/data/*.json`.
include!(concat!(env!("OUT_DIR"), "/snippets_data.rs"));

#[derive(Debug, Clone, Default)]
pub struct Registry {
    /// Variables substituted for `${name}` in snippets.
    pub variables: HashMap<String, String>,
    /// User markup abbreviation aliases (override built-in data).
    user_markup_abbreviations: HashMap<String, String>,
    /// User markup raw snippets (literal output text).
    user_markup_snippets: HashMap<String, String>,
    /// User CSS snippets.
    user_css_snippets: HashMap<String, String>,
    /// Derived CSS index for user snippets: property name → canonical key.
    user_css_properties: HashMap<String, String>,
}

/// Extract the property name from a CSS snippet value when it is a
/// property-form snippet (`prop` or `prop:a|b|c`).
/// Must stay in sync with `css_property_name` in `build.rs`.
pub fn css_property_name(value: &str) -> Option<&str> {
    if value.contains('\n') {
        return None;
    }
    let v = value.trim_end_matches(';');
    let prop = match v.find(':') {
        Some(i) => v[..i].trim(),
        None => v,
    };
    if prop.is_empty() || !prop.chars().all(|c| c.is_ascii_lowercase() || c == '-') {
        return None;
    }
    Some(prop)
}

fn static_lookup(table: &'static [(&'static str, &'static str)], key: &str) -> Option<&'static str> {
    table
        .binary_search_by(|(k, _)| (*k).cmp(key))
        .ok()
        .map(|i| table[i].1)
}

fn insert_split(map: &mut HashMap<String, String>, keys: &str, value: String) {
    let mut aliases = keys.split('|').map(str::trim).filter(|a| !a.is_empty());
    let Some(first) = aliases.next() else {
        return;
    };
    let first = first.to_string();
    map.insert(first, value.clone());
    for alias in aliases {
        map.insert(alias.to_string(), value.clone());
    }
}

impl Registry {
    /// The built-in registry (emmet's default snippets; static data).
    pub fn builtin() -> Self {
        let mut r = Registry::default();
        for (k, v) in VARIABLES {
            r.variables.insert((*k).to_string(), (*v).to_string());
        }
        r
    }

    /// Look up a markup abbreviation alias.
    pub fn markup_abbreviation(&self, name: &str) -> Option<&str> {
        if let Some(v) = self.user_markup_abbreviations.get(name) {
            return Some(v);
        }
        static_lookup(MARKUP_ABBREVIATIONS, name)
    }

    /// Look up a user markup raw snippet.
    pub fn markup_snippet(&self, name: &str) -> Option<&str> {
        self.user_markup_snippets.get(name).map(String::as_str)
    }

    /// Look up a CSS snippet value (user entries override built-in ones).
    pub fn css_snippet(&self, key: &str) -> Option<&str> {
        if let Some(v) = self.user_css_snippets.get(key) {
            return Some(v);
        }
        static_lookup(CSS_SNIPPETS, key)
    }

    /// Canonical key (shortest) for a CSS property name.
    pub fn css_property_key(&self, property: &str) -> Option<&str> {
        if let Some(k) = self.user_css_properties.get(property) {
            return Some(k);
        }
        static_lookup(CSS_PROPERTIES, property)
    }

    /// All CSS property names (built-in static + user).
    pub fn css_property_names(&self) -> impl Iterator<Item = &str> {
        CSS_PROPERTY_NAMES
            .iter()
            .copied()
            .chain(self.user_css_properties.keys().map(String::as_str))
    }

    /// Merge a user `snippets.json` (Emmet extensions format):
    ///
    /// ```json
    /// {
    ///   "variables": { "lang": "ja" },
    ///   "html": {
    ///     "snippets": { "mydiv": "<div>${0}</div>" },
    ///     "abbreviations": { "bq": "blockquote.cite" }
    ///   },
    ///   "css": {
    ///     "snippets": { "mycolor": "color: red;" }
    ///   }
    /// }
    /// ```
    ///
    /// User entries override built-in ones with the same key.
    pub fn merge_user_json(&mut self, json: &Value) -> Result<(), String> {
        let Some(obj) = json.as_object() else {
            return Err("snippets.json must be a JSON object".into());
        };

        if let Some(vars) = obj.get("variables").and_then(Value::as_object) {
            for (k, v) in vars {
                if let Some(s) = v.as_str() {
                    self.variables.insert(k.clone(), s.to_string());
                }
            }
        }

        for (section, val) in obj {
            if section == "variables" {
                continue;
            }
            let Some(sec) = val.as_object() else {
                continue;
            };
            let css = is_css_section(section);

            if let Some(snips) = sec.get("snippets").and_then(Value::as_object) {
                for (k, v) in snips {
                    let Some(s) = v.as_str() else { continue };
                    if css {
                        for alias in k.split('|') {
                            self.user_css_snippets
                                .insert(alias.trim().to_string(), s.to_string());
                        }
                    } else {
                        for alias in k.split('|') {
                            self.user_markup_snippets
                                .insert(alias.trim().to_string(), s.to_string());
                        }
                    }
                }
            }
            if let Some(abbrs) = sec.get("abbreviations").and_then(Value::as_object) {
                for (k, v) in abbrs {
                    let Some(s) = v.as_str() else { continue };
                    if css {
                        for alias in k.split('|') {
                            self.user_css_snippets
                                .insert(alias.trim().to_string(), s.to_string());
                        }
                    } else {
                        insert_split(&mut self.user_markup_abbreviations, k, s.to_string());
                    }
                }
            }
        }
        self.rebuild_user_css_index();
        Ok(())
    }

    /// Rebuild the derived CSS index for user snippets.
    fn rebuild_user_css_index(&mut self) {
        self.user_css_properties.clear();
        for (key, value) in &self.user_css_snippets {
            let Some(prop) = css_property_name(value) else {
                continue;
            };
            let prop = prop.to_string();
            match self.user_css_properties.get(&prop) {
                Some(existing) if (key.len(), key.as_str()) >= (existing.len(), existing.as_str()) => {}
                _ => {
                    self.user_css_properties.insert(prop, key.clone());
                }
            }
        }
    }

    /// All markup snippet/abbreviation keys (for suggestion completions).
    pub fn markup_keys(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = MARKUP_ABBREVIATIONS
            .iter()
            .map(|(k, _)| *k)
            .chain(self.user_markup_abbreviations.keys().map(String::as_str))
            .chain(self.user_markup_snippets.keys().map(String::as_str))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// All CSS snippet keys (for suggestion completions).
    pub fn css_keys(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = CSS_SNIPPETS
            .iter()
            .map(|(k, _)| *k)
            .chain(self.user_css_snippets.keys().map(String::as_str))
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }
}

pub fn is_css_section(section: &str) -> bool {
    matches!(
        section,
        "css" | "scss" | "sass" | "less" | "postcss" | "stylus" | "stylesheet"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_data() {
        let r = Registry::builtin();
        assert_eq!(r.markup_abbreviation("a:link"), Some("a[href='http://${0}']"));
        assert_eq!(r.markup_abbreviation("input:t"), Some("inp[type=text]"));
        assert_eq!(r.markup_abbreviation("html:5"), Some("!!!+doc"));
        assert_eq!(r.variables.get("lang").map(String::as_str), Some("en"));
        assert!(r.css_snippet("@media").is_some());
        assert!(r.css_snippet("@m").is_some());
        assert!(r.css_snippet("m").is_some());
        assert!(r.css_snippet("bd").is_some());
        // Static tables are sorted (binary search precondition).
        assert!(MARKUP_ABBREVIATIONS.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(CSS_SNIPPETS.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(CSS_PROPERTIES.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(CSS_PROPERTY_NAMES.windows(2).all(|w| w[0] < w[1]));
        // Derived index picks the canonical (shortest) key per property.
        assert_eq!(r.css_property_key("color"), Some("c"));
        assert_eq!(r.css_property_key("width"), Some("w"));
        assert_eq!(r.css_property_key("margin-top"), Some("mt"));
    }

    #[test]
    fn merge_user_snippets() {
        let mut r = Registry::builtin();
        let user = serde_json::json!({
            "variables": { "lang": "ja", "myvar": "hello" },
            "html": {
                "snippets": { "mydiv": "<div class=\"x\">${0}</div>" },
                "abbreviations": { "bq": "blockquote.cite", "hero": "section.hero>h1+h2" }
            },
            "css": {
                "snippets": { "mycolor": "color: red;" }
            }
        });
        r.merge_user_json(&user).unwrap();
        assert_eq!(r.variables.get("lang").map(String::as_str), Some("ja"));
        assert_eq!(r.markup_abbreviation("bq"), Some("blockquote.cite"));
        assert_eq!(r.markup_abbreviation("hero"), Some("section.hero>h1+h2"));
        assert!(r.markup_snippet("mydiv").is_some());
        assert_eq!(r.css_snippet("mycolor"), Some("color: red;"));
        assert_eq!(r.css_property_key("color"), Some("mycolor"));
        // Built-in data is still reachable after merging.
        assert_eq!(r.markup_abbreviation("a:link"), Some("a[href='http://${0}']"));
    }
}
