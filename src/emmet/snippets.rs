//! Snippet registry: emmet.io's default snippet data plus user extensions
//! (`extensionsPath` → `snippets.json`) and variables.
//!
//! Data sources (bundled from the emmet repo, MIT):
//! - `data/html.json`: abbreviation → abbreviation expansions
//! - `data/css.json`: abbreviation → CSS snippet (property with value
//!   alternatives, or raw text)
//! - `data/variables.json`: default variables (`lang`, `charset`, …)

use std::collections::HashMap;
use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct Registry {
    /// Variables substituted for `${name}` in snippets.
    pub variables: HashMap<String, String>,
    /// Markup abbreviation aliases: alias → abbreviation string (re-parsed).
    pub markup_abbreviations: HashMap<String, String>,
    /// Markup raw snippets: alias → literal output text (fields/vars allowed).
    pub markup_snippets: HashMap<String, String>,
    /// CSS snippets: alias → CSS snippet value (property or raw text).
    pub css_snippets: HashMap<String, String>,
    /// Derived CSS index: property name → canonical (shortest) key.
    pub css_properties: HashMap<String, String>,
    /// All CSS property names (for fuzzy matching).
    pub css_property_names: Vec<String>,
}

/// Extract the property name from a CSS snippet value when it is a
/// property-form snippet (`prop` or `prop:a|b|c`).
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

/// Deserialize a JSON object of string values into pairs without building an
/// intermediate hash map.
struct Pairs(Vec<(String, String)>);

impl<'de> serde::Deserialize<'de> for Pairs {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Pairs;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON object of string values")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Pairs, A::Error> {
                let mut out = Vec::with_capacity(map.size_hint().unwrap_or(0));
                while let Some((k, v)) = map.next_entry::<String, String>()? {
                    out.push((k, v));
                }
                Ok(Pairs(out))
            }
        }
        d.deserialize_map(V)
    }
}

impl Registry {
    /// The built-in registry (emmet's default snippets).
    pub fn builtin() -> Self {
        let mut r = Registry::default();

        let vars: HashMap<String, String> =
            serde_json::from_str(include_str!("data/variables.json")).unwrap_or_default();
        r.variables = vars;

        let html: Vec<(String, String)> = serde_json::from_str::<Pairs>(include_str!("data/html.json"))
            .map(|p| p.0)
            .unwrap_or_default();
        for (k, v) in html {
            insert_split(&mut r.markup_abbreviations, &k, v);
        }

        let css: Vec<(String, String)> = serde_json::from_str::<Pairs>(include_str!("data/css.json"))
            .map(|p| p.0)
            .unwrap_or_default();
        for (k, v) in css {
            insert_split(&mut r.css_snippets, &k, v);
        }
        r.rebuild_css_index();

        r
    }

    /// Rebuild the derived CSS index (property → canonical key).
    fn rebuild_css_index(&mut self) {
        self.css_properties.clear();
        for (key, value) in &self.css_snippets {
            let Some(prop) = css_property_name(value) else {
                continue;
            };
            let prop = prop.to_string();
            match self.css_properties.get(&prop) {
                Some(existing) if (key.len(), key.as_str()) >= (existing.len(), existing.as_str()) => {}
                _ => {
                    self.css_properties.insert(prop, key.clone());
                }
            }
        }
        self.css_property_names = self.css_properties.keys().cloned().collect();
        self.css_property_names.sort_unstable();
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
                            self.css_snippets.insert(alias.trim().to_string(), s.to_string());
                        }
                    } else {
                        for alias in k.split('|') {
                            self.markup_snippets.insert(alias.trim().to_string(), s.to_string());
                        }
                    }
                }
            }
            if let Some(abbrs) = sec.get("abbreviations").and_then(Value::as_object) {
                for (k, v) in abbrs {
                    let Some(s) = v.as_str() else { continue };
                    if css {
                        for alias in k.split('|') {
                            self.css_snippets.insert(alias.trim().to_string(), s.to_string());
                        }
                    } else {
                        insert_split(&mut self.markup_abbreviations, k, s.to_string());
                    }
                }
            }
        }
        self.rebuild_css_index();
        Ok(())
    }

    /// All markup snippet/abbreviation keys (for suggestion completions).
    pub fn markup_keys(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = self
            .markup_abbreviations
            .keys()
            .chain(self.markup_snippets.keys())
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// All CSS snippet keys (for suggestion completions).
    pub fn css_keys(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = self.css_snippets.keys().map(String::as_str).collect();
        keys.sort_unstable();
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
        assert_eq!(r.markup_abbreviations.get("a:link").map(String::as_str), Some("a[href='http://${0}']"));
        assert_eq!(r.markup_abbreviations.get("input:t").map(String::as_str), Some("inp[type=text]"));
        assert_eq!(r.markup_abbreviations.get("html:5").map(String::as_str), Some("!!!+doc"));
        assert_eq!(r.variables.get("lang").map(String::as_str), Some("en"));
        assert!(r.css_snippets.contains_key("@media"));
        assert!(r.css_snippets.contains_key("@m"));
        assert!(r.css_snippets.contains_key("m"));
        assert!(r.css_snippets.contains_key("bd"));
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
        assert_eq!(r.markup_abbreviations.get("bq").map(String::as_str), Some("blockquote.cite"));
        assert_eq!(r.markup_abbreviations.get("hero").map(String::as_str), Some("section.hero>h1+h2"));
        assert!(r.markup_snippets.contains_key("mydiv"));
        assert_eq!(r.css_snippets.get("mycolor").map(String::as_str), Some("color: red;"));
    }
}
