//! Static markup knowledge: void elements, known tags, inline elements,
//! implicit tag resolution, the lorem vocabulary and the trailing-`+`
//! family of aliases (`ul+`, `table+`, …).

use super::parser::{Elem, Item};

/// HTML void elements (no closing tag).
pub const VOID: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
    "source", "track", "wbr",
];

/// Well-known HTML tag names (used to decide whether a bare word looks like a
/// valid Emmet abbreviation).
pub const KNOWN_TAGS: &[&str] = &[
    "a", "abbr", "address", "area", "article", "aside", "audio", "b", "base", "bdi", "bdo",
    "blockquote", "body", "br", "button", "canvas", "caption", "cite", "code", "col", "colgroup",
    "data", "datalist", "dd", "del", "details", "dfn", "dialog", "div", "dl", "dt", "em",
    "embed", "fieldset", "figcaption", "figure", "footer", "form", "h1", "h2", "h3", "h4", "h5",
    "h6", "head", "header", "hgroup", "hr", "html", "i", "iframe", "img", "input", "ins", "kbd",
    "label", "legend", "li", "link", "main", "map", "mark", "menu", "meta", "meter", "nav",
    "noscript", "object", "ol", "optgroup", "option", "output", "p", "param", "picture",
    "pre", "progress", "q", "rp", "rt", "ruby", "s", "samp", "script", "search", "section",
    "select", "slot", "small", "source", "span", "strong", "style", "sub", "summary", "sup",
    "table", "tbody", "td", "template", "textarea", "tfoot", "th", "thead", "time", "title",
    "tr", "track", "u", "ul", "var", "video", "wbr",
];

/// Tags suggested as completions (matches emmet-helper's `htmlData.tags`
/// plus `lorem`).
pub const COMMON_TAGS: &[&str] = &[
    "body", "head", "html", "address", "blockquote", "dd", "div", "section", "article", "aside",
    "header", "footer", "nav", "menu", "dl", "dt", "fieldset", "form", "frame", "frameset", "h1",
    "h2", "h3", "h4", "h5", "h6", "iframe", "noframes", "object", "ol", "p", "ul", "applet",
    "center", "dir", "hr", "pre", "a", "abbr", "acronym", "area", "b", "base", "basefont", "bdo",
    "big", "br", "button", "caption", "cite", "code", "col", "colgroup", "del", "dfn", "em",
    "font", "i", "img", "input", "ins", "isindex", "kbd", "label", "legend", "li", "link", "map",
    "meta", "noscript", "optgroup", "option", "param", "q", "s", "samp", "script", "select",
    "small", "span", "strike", "strong", "style", "sub", "sup", "table", "tbody", "td",
    "textarea", "tfoot", "th", "thead", "title", "tr", "tt", "u", "var", "canvas", "main",
    "figure", "plaintext", "figcaption", "hgroup", "details", "summary", "audio", "bdi", "data",
    "datalist", "dialog", "embed", "mark", "math", "meter", "output", "picture", "portal",
    "progress", "rp", "rt", "ruby", "search", "slot", "source", "template", "time", "track",
    "video", "wbr", "lorem",
];

/// Implicit child tag for a given parent (used for `ul>.item` etc.).
/// Follows emmet.io's `implicit-tag.ts`.
pub fn implicit_child(parent: &str) -> Option<&'static str> {
    Some(match parent {
        "p" => "span",
        "ul" | "ol" => "li",
        "table" => "tr",
        "tr" => "td",
        "tbody" | "thead" | "tfoot" => "tr",
        "colgroup" => "col",
        "select" | "optgroup" => "option",
        "audio" | "video" | "picture" => "source",
        "object" => "param",
        "map" => "area",
        _ => return None,
    })
}

/// Inline-level elements (emmet.io's default `inlineElements` list). Used both
/// for formatting (no line breaks between inline siblings) and for implicit
/// tag resolution (inline parent → `span`).
pub const INLINE_TAGS: &[&str] = &[
    "a", "abbr", "acronym", "applet", "b", "basefont", "bdo", "big", "br", "button", "cite",
    "code", "del", "dfn", "em", "font", "i", "img", "input", "ins", "kbd", "label", "map",
    "object", "q", "samp", "select", "small", "span", "strong", "sub", "sup", "textarea", "tt",
    "var",
];

pub fn is_inline_tag(tag: &str) -> bool {
    INLINE_TAGS.contains(&tag.to_ascii_lowercase().as_str())
}

/// HTML boolean attributes (emmet.io's default `output.booleanAttributes`):
/// rendered without a value even when no value is given.
pub const BOOLEAN_ATTRS: &[&str] = &[
    "allowfullscreen", "amp", "async", "autofocus", "autoplay", "checked", "compact",
    "controls", "declare", "default", "defaultischecked", "defer", "disabled", "enabled",
    "formnovalidate", "hidden", "indeterminate", "inert", "ismap", "itemscope", "loop",
    "multiple", "muted", "nohref", "noresize", "noshade", "novalidate", "nowrap", "open",
    "pauseonexit", "readonly", "required", "reversed", "scoped", "seamless", "selected",
    "sortable", "truespeed", "typemustmatch", "visible",
];

pub fn is_boolean_attr(name: &str) -> bool {
    BOOLEAN_ATTRS.contains(&name.to_ascii_lowercase().as_str())
}

/// Word count for a lorem generator abbreviation (`lorem`, `lorem10`, …).
pub fn lorem_count(name: &str) -> Option<usize> {
    for prefix in ["lorem", "lipsum"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            if rest.is_empty() {
                return Some(30);
            }
            if let Ok(n) = rest.parse() {
                return Some(n);
            }
        }
    }
    None
}

/// Result of resolving a trailing-`+` alias (`ul+` → `ul>li`).
pub struct PlusResolved {
    pub tag: String,
    pub children: Vec<Item>,
}

fn child(name: &str) -> Item {
    Item::Elem(Elem {
        name: Some(name.into()),
        ..Default::default()
    })
}

/// Resolve aliases with a dangling `+` (`ul+`, `dl+`, …). These are not part
/// of emmet.io's snippet data but are widely known from the cheat sheet and
/// kept as a convenience.
pub fn resolve_dangling_plus(name: &str) -> Option<PlusResolved> {
    let children: Vec<Item> = match name {
        "ul" | "ol" => vec![child("li")],
        "dl" => vec![child("dt"), child("dd")],
        "table" => vec![Item::Elem(Elem {
            name: Some("tr".into()),
            children: vec![child("td")],
            ..Default::default()
        })],
        "tr" => vec![child("td")],
        "select" | "optgroup" => vec![child("option")],
        "map" => vec![child("area")],
        _ => return None,
    };
    Some(PlusResolved {
        tag: name.into(),
        children,
    })
}

/// The lorem-ipsum vocabulary used by the `lorem` generator.
pub const LOREM_WORDS: &[&str] = &[
    "ipsum", "dolor", "sit", "amet", "consectetur", "adipiscing", "elit", "sed", "do",
    "eiusmod", "tempor", "incididunt", "ut", "labore", "et", "dolore", "magna", "aliqua",
    "enim", "ad", "minim", "veniam", "quis", "nostrud", "exercitation", "ullamco", "laboris",
    "nisi", "aliquip", "ex", "ea", "commodo", "consequat", "duis", "aute", "irure", "in",
    "reprehenderit", "voluptate", "velit", "esse", "cillum", "eu", "fugiat", "nulla",
    "pariatur", "excepteur", "sint", "occaecat", "cupidatat", "non", "proident", "sunt",
    "culpa", "qui", "officia", "deserunt", "mollit", "anim", "id", "est", "laborum",
];
