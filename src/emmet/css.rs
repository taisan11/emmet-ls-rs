//! CSS abbreviation expansion, driven by the snippet registry
//! (`data/css.json` + user extensions).
//!
//! A CSS snippet is either:
//! - a *property* snippet: `"bd": "border:${1:1px} ${2:solid} ${3:#000}"` —
//!   `property` plus value alternatives separated by `|` (the first is the
//!   default; an empty alternative is the caret position), or
//! - a *raw* snippet: `"@m|@media": "@media ${1:screen} {\n\t${0}\n}"` —
//!   emitted verbatim.
//!
//! Typed values (`m10`, `w100p`, `d:ib`, `c#3`) are expanded by the built-in
//! value parser: numbers get the property's default unit, short unit
//! suffixes (`p`, `e`, `r`, `x`) are translated, colors are expanded, and
//! bare words are matched against the snippet's keywords (exact match or
//! word initials, e.g. `sb` → `space-between`).

use std::collections::HashMap;
use super::snippets::Registry;
use super::CssOptions;

#[derive(Clone, Copy, PartialEq)]
enum Unit {
    /// Lengths: append `px` to bare numbers (floats get `em`).
    Px,
    /// Unitless properties (z-index, opacity, …).
    None,
}

#[derive(Debug, Clone)]
enum CssSnippet {
    /// `property` or `property:alt1|alt2|…`.
    Property { property: String, alts: Vec<String> },
    /// Raw text snippet.
    Raw(String),
}

/// Expand a CSS abbreviation to a declaration.
/// `snippet` controls whether placeholders (`${1:…}`) are kept.
pub fn expand(abbr: &str, snippet: bool, registry: &Registry, opts: &CssOptions) -> Option<String> {
    let abbr = abbr.trim();
    if abbr.is_empty() {
        return None;
    }

    // `!important` suffix.
    let (abbr, important) = match abbr.strip_suffix('!') {
        Some(a) => (a.trim_end(), " !important"),
        None => (abbr, ""),
    };
    if abbr.is_empty() {
        return None;
    }

    let (kw, value) = split_keyword(abbr, registry)?;

    // 1. Exact key match in the registry.
    if let Some(entry) = registry.css_snippets.get(kw) {
        return expand_entry(entry, value, snippet, registry, important, opts);
    }

    // 2. Exact property name (e.g. the user typed `margin-top` in full).
    if let Some(key) = registry.css_properties.get(kw)
        && let Some(entry) = registry.css_snippets.get(key)
    {
        return expand_entry(entry, value, snippet, registry, important, opts);
    }

    // 3. Fuzzy match over keys and property names.
    let mut candidates: Vec<&str> = registry.css_keys();
    candidates.extend(registry.css_property_names.iter().map(String::as_str));
    let mut best: Option<(u32, &str)> = None;
    for cand in candidates {
        if let Some(score) = fuzzy_score(kw, cand) {
            let key = score * 100 + cand.len() as u32;
            if best.as_ref().is_none_or(|(k, _)| key < *k) {
                best = Some((key, cand));
            }
        }
    }
    if let Some((_, cand)) = best {
        let entry = registry
            .css_snippets
            .get(cand)
            .or_else(|| {
                registry
                    .css_properties
                    .get(cand)
                    .and_then(|k| registry.css_snippets.get(k))
            })?;
        return expand_entry(entry, value, snippet, registry, important, opts);
    }

    None
}

/// Suggest matching CSS snippet keys for a typed prefix, with their
/// expansions. Used for `showAbbreviationSuggestions`.
pub fn suggestions(prefix: &str, snippet: bool, registry: &Registry, opts: &CssOptions) -> Vec<(String, String)> {
    let lower = prefix.to_ascii_lowercase();
    registry
        .css_keys()
        .into_iter()
        .filter(|k| k.starts_with(&lower) && *k != lower)
        .filter_map(|k| expand(k, snippet, registry, opts).map(|text| (k.to_string(), text)))
        .take(25)
        .collect()
}

/// Expand one registry entry (already resolved to a value string).
fn expand_entry(
    entry: &str,
    typed_value: Option<&str>,
    snippet: bool,
    registry: &Registry,
    important: &str,
    opts: &CssOptions,
) -> Option<String> {
    match classify(entry) {
        CssSnippet::Raw(raw) => Some(render_fields_text(&raw, snippet, &registry.variables)),
        CssSnippet::Property { property, alts } => {
            let keywords = collect_keywords(&alts);
            let value: String = match typed_value {
                Some(v) if !v.is_empty() => expand_value(&property, v, &keywords, opts),
                _ => {
                    let default = alts.first().cloned().unwrap_or_default();
                    render_fields_text(&default, snippet, &registry.variables)
                }
            };
            if value.is_empty() {
                if snippet {
                    Some(format!("{property}: $0{important};"))
                } else {
                    Some(format!("{property}: {important};"))
                }
            } else {
                Some(format!("{property}: {value}{important};"))
            }
        }
    }
}

/// Split an abbreviation into (keyword, value).
fn split_keyword<'a>(abbr: &'a str, registry: &Registry) -> Option<(&'a str, Option<&'a str>)> {
    // A whole-abbreviation exact match (e.g. `@m`, `bd`, `cm`).
    if registry.css_snippets.contains_key(abbr) {
        return Some((abbr, None));
    }
    // Explicit `:` separator, e.g. `d:ib`.
    if let Some(pos) = abbr.find(':') {
        let kw = &abbr[..pos];
        let value = &abbr[pos + 1..];
        if kw.is_empty() || !kw.chars().all(is_keyword_char) {
            return None;
        }
        return Some((kw, Some(value)));
    }
    // A value can start at a digit, `#` (color) or `.` followed by a digit.
    let chars: Vec<char> = abbr.chars().collect();
    let mut split = None;
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_digit()
            || c == '#'
            || (c == '.' && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit()))
        {
            split = Some(i);
            break;
        }
        if !is_keyword_char(c) {
            return None;
        }
    }
    match split {
        Some(i) => {
            let raw_kw = abbr.get(..i)?;
            // A trailing `-` right before the value marks a negative number
            // (`m-10` → `margin: -10px`).
            let (kw, negative) = match raw_kw.strip_suffix('-') {
                Some(k) => (k, true),
                None => (raw_kw, false),
            };
            if kw.is_empty() {
                return None;
            }
            let value_start = if negative { i - 1 } else { i };
            Some((kw, Some(&abbr[value_start..])))
        }
        None => {
            // Full property names take precedence over the `alias-value`
            // form (e.g. `z-index` must not split).
            if registry.css_properties.contains_key(abbr) {
                return Some((abbr, None));
            }
            // No explicit value: try `alias-value` form, e.g. `d-b`.
            if let Some(pos) = abbr.find('-') {
                let kw = &abbr[..pos];
                let value = &abbr[pos + 1..];
                if !kw.is_empty() && !value.is_empty() && registry.css_snippets.contains_key(kw) {
                    return Some((kw, Some(value)));
                }
            }
            Some((abbr, None))
        }
    }
}

fn is_keyword_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '@'
}

/// Classify a registry value as property snippet or raw snippet.
fn classify(value: &str) -> CssSnippet {
    let Some(prop) = super::snippets::css_property_name(value) else {
        return CssSnippet::Raw(value.to_string());
    };
    let v = value.trim_end_matches(';');
    let rest = v.find(':').map(|i| v[i + 1..].trim());
    let alts = rest
        .map(|r| r.split('|').map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();
    CssSnippet::Property {
        property: prop.to_string(),
        alts,
    }
}

/// Score how well `cand` matches the typed keyword `kw`.
/// `None` means no match. Lower is better.
fn fuzzy_score(kw: &str, cand: &str) -> Option<u32> {
    if kw.len() < 2 {
        return None;
    }
    if cand.starts_with(kw) {
        return Some(0);
    }
    // Subsequence match: every keyword char appears in order.
    let mut it = cand.chars();
    let mut total_skips = 0u32;
    for c in kw.chars() {
        loop {
            match it.next() {
                Some(x) if x == c => break,
                Some(_) => {
                    total_skips += 1;
                    if total_skips > 4 {
                        return None;
                    }
                }
                None => return None,
            }
        }
    }
    Some(1 + total_skips)
}

/// Render `${…}` fields / variables in a value: snippet mode keeps numbered
/// fields, plain mode replaces them with their placeholders.
fn render_fields_text(text: &str, snippet: bool, variables: &HashMap<String, String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(pos) = rest.find("${") {
        out.push_str(&rest[..pos]);
        let bytes = rest.as_bytes();
        let mut depth = 1usize;
        let mut i = pos + 2;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        if depth != 0 || i >= bytes.len() {
            out.push_str(&rest[pos..]);
            return out;
        }
        let inner = &rest[pos + 2..i];
        rest = &rest[i + 1..];
        let (num, ph) = match inner.find(':') {
            Some(j) => (&inner[..j], Some(&inner[j + 1..])),
            None => (inner, None),
        };
        if let Ok(n) = num.trim().parse::<u32>() {
            if snippet {
                out.push_str("${");
                out.push_str(inner);
                out.push('}');
            } else if n != 0 && let Some(ph) = ph {
                out.push_str(ph);
            }
        } else if let Some(v) = variables.get(inner.trim()) {
            out.push_str(v);
        }
    }
    out.push_str(rest);
    out
}

/// Extract matchable keywords from value alternatives: literal words plus
/// `${n:placeholder}` placeholder texts.
fn collect_keywords(alts: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for alt in alts {
        let stripped = render_fields_text(alt, false, &HashMap::new());
        for w in stripped.split_whitespace() {
            out.push(w.to_string());
        }
    }
    out
}

/// Global value keywords (`stylesheet.keywords`): exact match or word initials.
fn global_keyword(word: &str, opts: &CssOptions) -> Option<String> {
    for kw in &opts.keywords {
        if kw.eq_ignore_ascii_case(word) {
            return Some(kw.clone());
        }
    }
    for kw in &opts.keywords {
        if initials(kw) == word {
            return Some(kw.clone());
        }
    }
    None
}

/// Expand the typed value part of an abbreviation into a CSS value string.
fn expand_value(prop: &str, value: &str, keywords: &[String], opts: &CssOptions) -> String {
    let parts = split_values(value);
    parts
        .iter()
        .map(|p| expand_single_value(prop, p, keywords, opts))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Split a value into sub-values on `-` (space), keeping negative numbers.
fn split_values(value: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut chars = value.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '-' {
            cur.push(c);
            continue;
        }
        // Leading `-` of a sub-value (negative number).
        if cur.is_empty() {
            cur.push('-');
            continue;
        }
        parts.push(std::mem::take(&mut cur));
        // `--5` means the next sub-value is negative.
        if chars.peek() == Some(&'-') {
            chars.next();
            cur.push('-');
        }
    }
    if !cur.is_empty() && cur != "-" {
        parts.push(cur);
    }
    parts
}

fn expand_single_value(prop: &str, part: &str, keywords: &[String], opts: &CssOptions) -> String {
    if part.is_empty() {
        return String::new();
    }

    // Color shorthand: `#f` → `#fff`, `#ab` → `#aabb`, `#fc0` → `#fc0`.
    if let Some(hex) = part.strip_prefix('#') {
        let hex: String = hex.chars().filter(|c| c.is_ascii_hexdigit()).collect();
        return match hex.len() {
            1 => format!("#{}", hex.repeat(3)),
            2 => {
                let s = hex.as_str();
                format!("#{}{}{}{}", &s[0..1], &s[0..1], &s[1..2], &s[1..2])
            }
            _ => format!("#{hex}"),
        };
    }

    // Bare numbers (with optional unit suffix / decimal point).
    let numeric = part
        .strip_prefix('-')
        .unwrap_or(part)
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || c == '.');
    if numeric {
        return expand_number(default_unit(prop, opts), part, opts);
    }

    // Keyword lookup: exact, then word initials (`sb` → `space-between`),
    // then global keywords, then pass through.
    let lower = part.to_ascii_lowercase();
    for kw in keywords {
        if kw.to_ascii_lowercase() == lower {
            return kw.clone();
        }
    }
    for kw in keywords {
        if initials(kw) == lower {
            return kw.clone();
        }
    }
    if let Some(kw) = global_keyword(&lower, opts) {
        return kw;
    }
    part.to_string()
}

/// Word initials of a hyphen-separated keyword: `space-between` → `sb`.
fn initials(kw: &str) -> String {
    kw.split('-')
        .filter_map(|w| w.chars().next())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Default unit for bare numbers on a property (`stylesheet.unitless`).
fn default_unit(prop: &str, opts: &CssOptions) -> Unit {
    if opts.unitless.iter().any(|p| p == prop) {
        Unit::None
    } else {
        Unit::Px
    }
}

const UNITS: &[&str] = &[
    "px", "em", "rem", "ex", "ch", "vw", "vh", "vmin", "vmax", "%", "pt", "pc", "cm", "mm",
    "in", "deg", "grad", "rad", "turn", "ms", "s", "fr", "hz", "khz",
];

fn expand_number(unit: Unit, part: &str, opts: &CssOptions) -> String {
    // Handle negative numbers: `-10`, `-10p`, …
    let (sign, rest) = match part.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", part),
    };
    // Split digits from a trailing unit / short unit suffix.
    let (number, suffix) = match rest.find(|c: char| !c.is_ascii_digit() && c != '.') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };

    // `0` never gets a unit.
    if suffix.is_empty() {
        if number == "0" {
            return "0".into();
        }
        let value = match unit {
            Unit::Px => {
                // Floats get the float unit, integers the int unit
                // (emmet defaults: `em` / `px`).
                if number.contains('.') {
                    format!("{number}{}", opts.float_unit)
                } else {
                    format!("{number}{}", opts.int_unit)
                }
            }
            Unit::None => number.to_string(),
        };
        return format!("{sign}{value}");
    }

    // Short unit suffixes from `stylesheet.unitAliases` (`p` → `%`, …).
    if let Some(full) = opts.unit_aliases.get(suffix) {
        return format!("{sign}{number}{full}");
    }
    // Full unit or arbitrary word: keep as typed.
    if suffix.chars().all(|c| c.is_ascii_alphabetic()) && UNITS.contains(&suffix) {
        format!("{sign}{number}{suffix}")
    } else {
        part.to_string()
    }
}
