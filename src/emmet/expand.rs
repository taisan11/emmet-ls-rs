//! Markup expander: renders a parsed abbreviation tree into HTML/JSX,
//! following emmet.io's formatting rules:
//!
//! - Every block-level element is preceded by a newline + indentation,
//!   except the very first top-level element.
//! - Inline elements stay on the same line unless adjacent to a block-level
//!   element or in a run of 2+ inline elements.
//! - Text-only nodes (lorem, `{…}` values, `!!!` etc.) are never formatted.
//!
//! The expander is driven by the snippet [`Registry`]: element names are
//! resolved recursively through snippet abbreviations (`input:reset` →
//! `input:button[type=reset]` → `input[type=button]`), and `${…}` fields /
//! `${name}` variables are handled during rendering.

use super::aliases::{self, VOID};
use super::parser::{Attr, Elem, GroupMods, Item};
use super::snippets::Registry;
use super::{ExpandOptions, Profile};

/// Numbering scope created by `*N` repetition.
#[derive(Clone, Copy)]
struct Scope {
    i: u32,
    n: u32,
    base: u32,
    desc: bool,
}

/// Result of rendering one item: the resolved tag (for implicit resolution
/// context) and whether the item's last line was formatted (so the parent
/// knows whether to break the line before its closing tag).
struct Rendered {
    #[allow(dead_code)]
    tag: Option<String>,
    last_format: bool,
}

/// What an element abbreviation resolves to.
enum Resolution {
    /// Text-only node (`{text}`, `!!!`, `c`).
    Text,
    /// Lorem generator.
    Lorem(usize),
    /// Raw snippet text (user `snippets.json` markup snippets).
    Raw(String),
    /// Replaced by a parsed abbreviation (snippet alias). `abbr` is the
    /// snippet value that produced the items (used as the circular
    /// reference guard; `None` for builtin transformations).
    Items { items: Vec<Item>, abbr: Option<String> },
    /// A regular element tag (raw or implicit).
    Plain(String),
}

pub struct Renderer<'a> {
    profile: Profile,
    base_indent: &'a str,
    unit: &'a str,
    snippet: bool,
    registry: &'a Registry,
    wrap_text: Option<&'a str>,
    out: String,
    /// Byte offset of the last position where the final cursor (`$0`) may go.
    hole: Option<usize>,
    lorem_ix: u32,
    /// Snippet values currently being expanded (circular reference guard).
    resolving: Vec<String>,
    /// BEM options.
    bem_enabled: bool,
    bem_element: &'a str,
    bem_modifier: &'a str,
    /// Block names of ancestor elements (nearest last), for BEM lookup.
    bem_stack: Vec<Option<String>>,
    /// Inside a `<label>` element (label preprocessor).
    in_label: bool,
}

impl<'a> Renderer<'a> {
    pub fn new(profile: Profile, opts: &'a ExpandOptions, snippet: bool, registry: &'a Registry) -> Self {
        Renderer {
            profile,
            base_indent: &opts.base_indent,
            unit: &opts.unit,
            snippet,
            registry,
            wrap_text: None,
            out: String::new(),
            hole: None,
            lorem_ix: 0,
            resolving: Vec::new(),
            bem_enabled: opts.bem_enabled,
            bem_element: &opts.bem_element,
            bem_modifier: &opts.bem_modifier,
            bem_stack: Vec::new(),
            in_label: false,
        }
    }

    /// Text to wrap into the abbreviation (Emmet's "wrap with abbreviation").
    pub fn with_wrap(mut self, text: Option<&'a str>) -> Self {
        self.wrap_text = text;
        self
    }

    pub fn render(mut self, items: &[Item]) -> Option<String> {
        self.render_items(items, None, false, false, 0, None);
        if let Some(text) = self.wrap_text {
            let pos = self.hole.unwrap_or(self.out.len());
            let indented = self.indent_wrapped_text(text, pos);
            self.out.insert_str(pos, &indented);
        } else if let (true, Some(hole)) = (self.snippet, self.hole) {
            self.out.insert_str(hole, "$0");
        }
        if self.out.is_empty() {
            None
        } else {
            Some(self.out)
        }
    }

    /// Re-indent continuation lines of wrapped text to the indentation of the
    /// line where it is inserted.
    fn indent_wrapped_text(&self, text: &str, pos: usize) -> String {
        let line_start = self.out[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line = &self.out[line_start..pos];
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let mut out = String::new();
        for (i, l) in text.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
                out.push_str(&indent);
            }
            out.push_str(l.trim_end_matches('\r'));
        }
        out
    }

    fn indent(&mut self, depth: usize) {
        self.out.push_str(self.base_indent);
        for _ in 0..depth {
            self.out.push_str(self.unit);
        }
    }

    /// Push text, escaping LSP snippet syntax when producing snippets.
    fn esc(&mut self, s: &str) {
        if !self.snippet {
            self.out.push_str(s);
            return;
        }
        for c in s.chars() {
            match c {
                '$' => self.out.push_str("\\$"),
                '{' => self.out.push_str("\\{"),
                '}' => self.out.push_str("\\}"),
                '\\' => self.out.push_str("\\\\"),
                _ => self.out.push(c),
            }
        }
    }

    /// Render a content value: substitute `${n:placeholder}` fields, `${0}`
    /// cursor markers, `${variable}` variables and `$#` wrap markers.
    fn value(&mut self, s: &str) {
        let mut rest = s;
        loop {
            let f = rest.find("${");
            let w = rest.find("$#");
            let (pos, is_wrap) = match (f, w) {
                (None, None) => break,
                (Some(a), Some(b)) if a <= b => (a, false),
                (Some(a), None) => (a, false),
                (None, Some(b)) | (Some(_), Some(b)) => (b, true),
            };
            self.esc(&rest[..pos]);
            if is_wrap {
                self.mark_hole();
                rest = &rest[pos + 2..];
                continue;
            }
            // Find the matching `}` for `${…}` (allowing nested braces).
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
                // Unterminated: emit literally.
                self.esc(&rest[pos..]);
                return;
            }
            let inner = rest[pos + 2..i].to_string();
            self.field(&inner);
            rest = &rest[i + 1..];
        }
        self.esc(rest);
    }

    fn field(&mut self, inner: &str) {
        let (num_part, placeholder) = match inner.find(':') {
            Some(i) => (&inner[..i], Some(&inner[i + 1..])),
            None => (inner, None),
        };
        if let Ok(n) = num_part.trim().parse::<u32>() {
            if n == 0 {
                self.mark_hole();
            } else if self.snippet {
                // Already valid LSP snippet syntax.
                self.out.push_str("${");
                self.out.push_str(inner);
                self.out.push('}');
            } else if let Some(ph) = placeholder {
                self.esc(ph);
            }
            return;
        }
        // Variable substitution (unknown variables expand to their name).
        if let Some(v) = self.registry.variables.get(inner.trim()) {
            let v = v.clone();
            self.esc(&v);
        } else {
            let name = inner.trim().to_string();
            self.esc(&name);
        }
    }

    fn mark_hole(&mut self) {
        self.hole = Some(self.out.len());
    }

    fn lorem(&mut self, count: usize) -> String {
        let seed = self.lorem_ix;
        self.lorem_ix = self.lorem_ix.wrapping_add(1);
        let words = aliases::LOREM_WORDS;
        let count = count.clamp(1, 1000);
        let mut out = String::from("Lorem");
        for j in 1..count {
            let idx = (seed.wrapping_mul(13) + (j * 7) as u32 + (j * j) as u32) as usize
                % words.len();
            out.push(' ');
            out.push_str(words[idx]);
        }
        out
    }

    /// Resolve an element abbreviation to its expansion form.
    fn resolve(&mut self, e: &Elem, parent_tag: Option<&str>) -> Resolution {
        let raw = e.name.as_deref();
        // Text-only node: no tag name and no attributes/modifiers.
        if raw.is_none() && e.id.is_none() && e.classes.is_empty() && e.attrs.is_empty() {
            return Resolution::Text;
        }
        let name = raw.unwrap_or_default().to_ascii_lowercase();
        if let Some(count) = aliases::lorem_count(&name) {
            return Resolution::Lorem(count);
        }
        if !name.is_empty() {
            // Convenience `ul+`-style aliases (checked first so that `select+`
            // gains children even though `select` is also a snippet).
            if e.dangling_plus
                && e.children.is_empty()
                && let Some(p) = aliases::resolve_dangling_plus(&name)
            {
                let mut elem = e.clone();
                elem.name = Some(p.tag);
                elem.dangling_plus = false;
                let mut children = p.children;
                children.append(&mut elem.children);
                elem.children = children;
                return Resolution::Items {
                    items: vec![Item::Elem(elem)],
                    abbr: None,
                };
            }
            // Raw user snippet (literal output text).
            if let Some(text) = self.registry.markup_snippets.get(&name) {
                return Resolution::Raw(text.clone());
            }
            // Abbreviation alias from the registry.
            if let Some(abbr) = self.registry.markup_abbreviations.get(&name).cloned()
                && !self.resolving.contains(&abbr)
                && let Ok(items) = super::parser::parse(&abbr)
            {
                let items = graft_user_mods(items, e);
                return Resolution::Items {
                    items,
                    abbr: Some(abbr),
                };
            }
        }
        Resolution::Plain(implicit_tag(raw, parent_tag))
    }

    /// Resolve the tag of an item for formatting decisions.
    fn tag_of(&self, item: &Item, parent_tag: Option<&str>, depth: u32) -> Option<String> {
        if depth > 8 {
            return None;
        }
        match item {
            Item::Elem(e) => {
                let raw = e.name.as_deref();
                if raw.is_none() && e.id.is_none() && e.classes.is_empty() && e.attrs.is_empty() {
                    return None;
                }
                let name = raw.unwrap_or_default().to_ascii_lowercase();
                if aliases::lorem_count(&name).is_some() {
                    return None;
                }
                if e.dangling_plus
                    && e.children.is_empty()
                    && let Some(p) = aliases::resolve_dangling_plus(&name)
                {
                    return Some(p.tag);
                }
                if self.registry.markup_snippets.contains_key(&name) {
                    return None;
                }
                if let Some(abbr) = self.registry.markup_abbreviations.get(&name)
                    && let Ok(items) = super::parser::parse(abbr)
                {
                    // Self-referential snippet (`option` → `option[value]`):
                    // the first element keeps the same name, so stop here.
                    if let Some(first) = items.iter().find_map(|it| match it {
                        Item::Elem(el) => Some(el),
                        _ => None,
                    }) {
                        let first_name = first.name.as_deref().unwrap_or_default();
                        if first_name.eq_ignore_ascii_case(&name) {
                            return Some(implicit_tag(first.name.as_deref(), parent_tag));
                        }
                    }
                    return items
                        .iter()
                        .find_map(|it| self.tag_of(it, parent_tag, depth + 1));
                }
                Some(implicit_tag(raw, parent_tag))
            }
            // Groups are transparent; treat as block for formatting.
            Item::Group { .. } => None,
        }
    }

    fn render_items(
        &mut self,
        items: &[Item],
        parent_tag: Option<&str>,
        has_parent: bool,
        force_first_format: bool,
        depth: usize,
        scope: Option<Scope>,
    ) -> Rendered {
        let n = items.len();
        let mut last = Rendered {
            tag: None,
            last_format: false,
        };
        if n == 0 {
            return last;
        }

        // Pre-pass: inline-ness of each item.
        let tags: Vec<Option<String>> = items
            .iter()
            .map(|it| self.tag_of(it, parent_tag, 0))
            .collect();
        let inline: Vec<bool> = items
            .iter()
            .zip(&tags)
            .map(|(it, tag)| match it {
                Item::Elem(_) => match tag.as_deref() {
                    // Text-only node (lorem / snippet): inline, never formatted.
                    None => true,
                    Some(t) => aliases::is_inline_tag(t),
                },
                Item::Group { .. } => false,
            })
            .collect();
        let is_snippet: Vec<bool> = items
            .iter()
            .enumerate()
            .map(|(i, it)| matches!(it, Item::Elem(_)) && tags[i].is_none())
            .collect();

        for (index, item) in items.iter().enumerate() {
            let format = if index == 0 && !has_parent && !force_first_format {
                // The very first top-level element is never formatted.
                false
            } else if is_snippet[index] {
                false
            } else if index == 0 && force_first_format {
                true
            } else if inline[index] {
                let prev_block = index > 0 && !inline[index - 1];
                let next_block = (index + 1..n).any(|j| !inline[j]);
                let run = run_length(&inline, index);
                (index == 0 && next_block) || prev_block || run >= 2
            } else {
                // Block element: formatted unless it is the very first
                // top-level element.
                !(index == 0 && !has_parent)
            };

            last = match item {
                Item::Elem(e) => self.render_elem(e, parent_tag, format, depth, scope),
                Item::Group { items, mods } => {
                    self.render_group(items, mods, parent_tag, has_parent, format, depth, scope)
                }
            };
        }
        last
    }

    #[allow(clippy::too_many_arguments)]
    fn render_group(
        &mut self,
        items: &[Item],
        mods: &GroupMods,
        parent_tag: Option<&str>,
        has_parent: bool,
        format_first: bool,
        depth: usize,
        scope: Option<Scope>,
    ) -> Rendered {
        let times = mods.times.unwrap_or(1);
        // Apply the group's modifiers to its children once.
        let applied: Vec<Item> = items
            .iter()
            .map(|it| match it {
                Item::Elem(e) => Item::Elem(merge_group_mods(e, mods)),
                Item::Group { items: inner, mods: im } => Item::Group {
                    items: inner.clone(),
                    mods: merge_group_mods_full(mods, im),
                },
            })
            .collect();
        let mut inner_last_format = false;
        for i in 0..times {
            let sc = match mods.times {
                Some(n) => Some(Scope { i, n, base: 1, desc: false }),
                None => scope,
            };
            // Copies after the first always start on a new line.
            let r = if i == 0 {
                self.render_items(&applied, parent_tag, has_parent, format_first, depth, sc)
            } else {
                self.render_items(&applied, parent_tag, true, true, depth, sc)
            };
            inner_last_format = r.last_format;
        }
        Rendered {
            tag: None,
            last_format: times > 1 || inner_last_format,
        }
    }

    fn render_elem(
        &mut self,
        e: &Elem,
        parent_tag: Option<&str>,
        format_first: bool,
        depth: usize,
        scope: Option<Scope>,
    ) -> Rendered {
        let times = e.times.unwrap_or(1);

        // Resolve the abbreviation (with circular-reference guard).
        let resolution = if self.resolving.len() > 16 {
            Resolution::Plain(implicit_tag(e.name.as_deref(), parent_tag))
        } else {
            self.resolve(e, parent_tag)
        };

        match resolution {
            Resolution::Text => {
                for i in 0..times {
                    let copy_format = if i == 0 { format_first } else { true };
                    if copy_format {
                        self.out.push('\n');
                        self.indent(depth);
                    }
                    let sc = self.copy_scope(e, i, scope);
                    if let Some(t) = &e.text
                        && !t.is_empty()
                    {
                        let t = substitute(t, sc);
                        let before = self.hole;
                        self.value(&t);
                        if self.hole == before {
                            self.mark_hole();
                        }
                    }
                }
                Rendered {
                    tag: None,
                    last_format: false,
                }
            }
            Resolution::Lorem(word_count) => {
                for i in 0..times {
                    let copy_format = if i == 0 { format_first } else { true };
                    if copy_format {
                        self.out.push('\n');
                        self.indent(depth);
                    }
                    let text = self.lorem(word_count);
                    if e.times.is_some_and(|t| t > 1) {
                        self.out.push_str("<p>");
                        self.esc(&text);
                        self.mark_hole();
                        self.out.push_str("</p>");
                    } else {
                        self.esc(&text);
                        self.mark_hole();
                    }
                }
                Rendered {
                    tag: None,
                    last_format: false,
                }
            }
            Resolution::Raw(text) => {
                for i in 0..times {
                    let copy_format = if i == 0 { format_first } else { true };
                    if copy_format {
                        self.out.push('\n');
                        self.indent(depth);
                    }
                    let before = self.hole;
                    self.value(&text);
                    if self.hole == before {
                        self.mark_hole();
                    }
                }
                Rendered {
                    tag: None,
                    last_format: false,
                }
            }
            Resolution::Items { items, abbr } => {
                let has_abbr = abbr.is_some();
                if let Some(a) = abbr {
                    self.resolving.push(a);
                }
                let mut last_format = false;
                for i in 0..times {
                    let sc = self.copy_scope(e, i, scope);
                    let ff = if i == 0 { format_first } else { true };
                    let r = self.render_items(&items, parent_tag, ff, ff, depth, sc);
                    last_format = r.last_format;
                }
                if has_abbr {
                    self.resolving.pop();
                }
                Rendered {
                    tag: None,
                    last_format: times > 1 || last_format,
                }
            }
            Resolution::Plain(tag) => {
                for i in 0..times {
                    let copy_format = if i == 0 { format_first } else { true };
                    if copy_format {
                        self.out.push('\n');
                        self.indent(depth);
                    }
                    let sc = self.copy_scope(e, i, scope);
                    self.render_single(e, &tag, depth, sc);
                }
                Rendered {
                    tag: Some(tag),
                    last_format: times > 1 || format_first,
                }
            }
        }
    }

    fn copy_scope(&self, e: &Elem, i: u32, outer: Option<Scope>) -> Option<Scope> {
        match e.times {
            Some(n) => Some(Scope {
                i,
                n,
                base: e.times_base,
                desc: e.times_desc,
            }),
            None => outer,
        }
    }

    fn render_single(
        &mut self,
        e: &Elem,
        tag: &str,
        depth: usize,
        scope: Option<Scope>,
    ) {
        // Hole marked before this element started rendering: an explicit
        // `${0}` field inside its attributes/text must not be overridden by
        // the implicit "empty element" hole.
        let hole_start = self.hole;

        // BEM class expansion (when enabled).
        let mut classes = e.classes.clone();
        let mut class_attr_override: Option<String> = None;
        let mut bem_block: Option<String> = None;
        if self.bem_enabled {
            let source: Vec<String> = if !classes.is_empty() {
                classes.clone()
            } else if let Some(attr) = e.attrs.iter().find(|a| a.name == "class") {
                attr.value
                    .as_deref()
                    .unwrap_or("")
                    .split_whitespace()
                    .map(str::to_string)
                    .collect()
            } else {
                Vec::new()
            };
            if !source.is_empty() {
                let (expanded, block) = self.bem_transform(&source);
                if !classes.is_empty() {
                    classes = expanded;
                } else {
                    class_attr_override = Some(expanded.join(" "));
                }
                bem_block = block;
            }
        }

        // Attributes: id, class, then explicit attributes.
        let mut attrs: Vec<Attr> = Vec::new();
        if let Some(id) = &e.id {
            attrs.push(Attr {
                name: "id".into(),
                value: Some(substitute(id, scope)),
                boolean: false,
            });
        }
        if !classes.is_empty() {
            let classes: Vec<String> = classes.iter().map(|c| substitute(c, scope)).collect();
            attrs.push(Attr {
                name: "class".into(),
                value: Some(classes.join(" ")),
                boolean: false,
            });
        }
        for a in &e.attrs {
            let raw_value = if a.name == "class" {
                class_attr_override.clone().or_else(|| a.value.clone())
            } else {
                a.value.clone()
            };
            let value = raw_value.as_ref().map(|v| substitute(v, scope));
            attrs.push(Attr {
                name: a.name.clone(),
                value,
                boolean: a.boolean,
            });
        }

        // `<label>` preprocessor: a label containing an input/textarea drops
        // its empty `for`; inputs inside a label drop their empty `id`.
        if tag == "label" && items_contain_input(self.registry, &e.children) {
            attrs.retain(|a| !(a.name == "for" && is_empty_attr_value(a.value.as_deref())));
        }
        if self.in_label && (tag == "input" || tag == "textarea") {
            attrs.retain(|a| !(a.name == "id" && is_empty_attr_value(a.value.as_deref())));
        }

        let children = &e.children;
        let text = e.text.as_ref().map(|t| substitute(t, scope));

        let is_void = VOID.contains(&tag);
        let empty = children.is_empty() && text.is_none();

        // Opening tag.
        self.out.push('<');
        self.out.push_str(tag);
        for a in &attrs {
            self.out.push(' ');
            self.esc(&a.name);
            if let Some(v) = &a.value {
                self.out.push_str("=\"");
                self.value(v);
                self.out.push('"');
            } else if a.boolean || aliases::is_boolean_attr(&a.name) {
                // Bare boolean attribute.
            } else {
                // Attribute without value: `src=""`.
                self.out.push_str("=\"\"");
            }
        }

        if is_void {
            match self.profile {
                Profile::Html => self.out.push('>'),
                Profile::Xhtml | Profile::Jsx => self.out.push_str(" />"),
            }
            if self.hole == hole_start {
                self.mark_hole();
            }
            return;
        }

        if e.self_close {
            self.out.push_str(" />");
            if self.hole == hole_start {
                self.mark_hole();
            }
            return;
        }

        if matches!(self.profile, Profile::Jsx) && empty {
            self.out.push_str(" />");
            if self.hole == hole_start {
                self.mark_hole();
            }
            return;
        }

        self.out.push('>');

        // Text value first (inline), then children.
        let has_text = text.is_some();
        if let Some(t) = text {
            self.value(&t);
            if self.hole == hole_start {
                self.mark_hole();
            }
        }

        if !children.is_empty() {
            let old_in_label = self.in_label;
            if tag == "label" {
                self.in_label = true;
            }
            if self.bem_enabled {
                self.bem_stack.push(bem_block);
            }
            let inner = self.render_items(children, Some(tag), true, false, depth + 1, scope);
            if self.bem_enabled {
                self.bem_stack.pop();
            }
            self.in_label = old_in_label;
            if inner.last_format {
                self.out.push('\n');
                self.indent(depth);
            }
        } else if !has_text && self.hole == hole_start {
            self.mark_hole();
        }

        self.out.push_str("</");
        self.out.push_str(tag);
        self.out.push('>');
    }

    /// Expand BEM class names for an element (emmet.io's `bem` addon):
    /// `b_m` → `b b_m`, `-e` → `b__e`, `_m` → `b_m`, etc.
    /// Returns the expanded classes and the element's block name.
    fn bem_transform(&self, source: &[String]) -> (Vec<String>, Option<String>) {
        // Step 1: expandClassNames — split `block_mod` into `block` + `block_mod`.
        let mut expanded: Vec<String> = Vec::new();
        for cl in source {
            if let Some(ix) = cl.find('_')
                && ix > 0
                && !cl.starts_with('-')
            {
                expanded.push(cl[..ix].to_string());
                expanded.push(cl[ix..].to_string());
            } else {
                expanded.push(cl.clone());
            }
        }
        dedup_classes(&mut expanded);
        let block = find_block_name(&expanded);

        // Step 2: expandShortNotation — `-element` and `_modifier`.
        let mut out: Vec<String> = Vec::new();
        for cl in &expanded {
            let original = cl.as_str();
            let mut rest = original;
            let mut prefix: Option<String> = None;
            if let Some((dashes, name)) = match_element(rest) {
                let blk = self.bem_block_name(dashes, &block);
                let p = format!("{blk}{}{name}", self.bem_element);
                out.push(p.clone());
                prefix = Some(p);
                rest = &rest[dashes + name.len()..];
            }
            if let Some((underscores, name)) = match_modifier(rest) {
                let p = match prefix {
                    Some(p) => p,
                    None => {
                        let blk = self.bem_block_name(underscores, &block);
                        out.push(blk.clone());
                        blk
                    }
                };
                out.push(format!("{p}{}{name}", self.bem_modifier));
                rest = &rest[underscores + name.len()..];
            }
            if rest == original {
                out.push(original.to_string());
            }
        }
        dedup_classes(&mut out);
        (out, block)
    }

    /// Block name lookup for BEM: `depth` 1 checks self then ancestors,
    /// `depth` 2 starts at the parent, etc.
    fn bem_block_name(&self, depth: usize, self_block: &Option<String>) -> String {
        let start = depth.saturating_sub(1);
        let mut idx = start;
        loop {
            let candidate = if idx == 0 {
                Some(self_block)
            } else {
                self.bem_stack.iter().rev().nth(idx - 1)
            };
            let Some(candidate) = candidate else {
                break;
            };
            if let Some(block) = candidate {
                return block.clone();
            }
            idx += 1;
        }
        String::new()
    }
}

/// Deduplicate class names, dropping empty entries (first occurrence wins).
fn dedup_classes(classes: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    classes.retain(|c| !c.is_empty() && seen.insert(c.clone()));
}

/// `-element` prefix: returns (dash count, element name).
fn match_element(s: &str) -> Option<(usize, &str)> {
    let dashes = s.chars().take_while(|c| *c == '-').count();
    if dashes == 0 {
        return None;
    }
    let rest = &s[dashes..];
    let first = rest.chars().next()?;
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    let mut end = rest.len();
    for (i, c) in rest.char_indices().skip(1) {
        if !(c.is_ascii_alphanumeric() || c == '-') {
            end = i;
            break;
        }
    }
    Some((dashes, &rest[..end]))
}

/// `_modifier` prefix: returns (underscore count, modifier name).
fn match_modifier(s: &str) -> Option<(usize, &str)> {
    let underscores = s.chars().take_while(|c| *c == '_').count();
    if underscores == 0 {
        return None;
    }
    let rest = &s[underscores..];
    let first = rest.chars().next()?;
    if !first.is_ascii_alphanumeric() {
        return None;
    }
    let mut end = rest.len();
    for (i, c) in rest.char_indices().skip(1) {
        if !(c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            end = i;
            break;
        }
    }
    Some((underscores, &rest[..end]))
}

/// Find the BEM block name among class names (emmet.io's `findBlockName`).
fn find_block_name(class_names: &[String]) -> Option<String> {
    let find = |pred: &dyn Fn(&str) -> bool| -> Option<String> {
        for cl in class_names {
            if match_element(cl).is_some() || match_modifier(cl).is_some() {
                break;
            }
            if pred(cl) {
                return Some(cl.clone());
            }
        }
        None
    };
    find(&|cl| {
        let mut cs = cl.chars();
        matches!(cs.next(), Some(c) if c.is_ascii_alphabetic()) && cs.next() == Some('-')
    })
    .or_else(|| find(&|cl| cl.chars().next().is_some_and(|c| c.is_ascii_alphabetic())))
}

/// Does the element list contain an `input` or `textarea` (resolving
/// snippet aliases like `inp`)?
fn items_contain_input(registry: &Registry, items: &[Item]) -> bool {
    items.iter().any(|it| match it {
        Item::Elem(e) => {
            if let Some(name) = e.name.as_deref() {
                let tag = terminal_tag(registry, name);
                if tag == "input" || tag == "textarea" {
                    return true;
                }
            }
            items_contain_input(registry, &e.children)
        }
        Item::Group { items: g, .. } => items_contain_input(registry, g),
    })
}

/// Follow a snippet alias chain to the terminal tag name (`inp` → `input`).
fn terminal_tag(registry: &Registry, name: &str) -> String {
    let mut cur = name.to_ascii_lowercase();
    for _ in 0..8 {
        let Some(abbr) = registry.markup_abbreviations.get(&cur) else {
            break;
        };
        let Ok(items) = super::parser::parse(abbr) else {
            break;
        };
        let Some(first) = items.iter().find_map(|it| match it {
            Item::Elem(el) => Some(el),
            _ => None,
        }) else {
            break;
        };
        let Some(n) = first.name.as_deref() else {
            break;
        };
        let n = n.to_ascii_lowercase();
        if n == cur {
            break;
        }
        cur = n;
    }
    cur
}

/// Is an attribute value "empty" for the label preprocessor? (no value, an
/// empty string, or a single field without placeholder like `${1}`)
fn is_empty_attr_value(v: Option<&str>) -> bool {
    match v {
        None => true,
        Some(s) => {
            let s = s.trim();
            if s.is_empty() {
                return true;
            }
            if let Some(inner) = s.strip_prefix("${").and_then(|x| x.strip_suffix('}')) {
                return !inner.is_empty() && inner.chars().all(|c| c.is_ascii_digit());
            }
            false
        }
    }
}

/// Resolve an implicit tag name (`ul>.item`, `.wrapper`), following emmet.io:
/// parent-based map, inline parent → `span`, otherwise `div`.
fn implicit_tag(raw_name: Option<&str>, parent_tag: Option<&str>) -> String {
    if let Some(raw) = raw_name {
        return raw.to_owned();
    }
    if let Some(p) = parent_tag {
        if let Some(child) = aliases::implicit_child(p) {
            return child.into();
        }
        if aliases::is_inline_tag(p) {
            return "span".into();
        }
    }
    "div".into()
}

/// Merge the user's modifiers (id, classes, attributes, text, children) from
/// the abbreviation onto a resolved snippet tree, following emmet.io:
/// attributes go to every top-level element, text to the first, children to
/// the deepest element.
fn graft_user_mods(mut items: Vec<Item>, e: &Elem) -> Vec<Item> {
    for item in items.iter_mut() {
        if let Item::Elem(top) = item {
            if e.id.is_some() {
                top.id = e.id.clone();
            }
            if !e.classes.is_empty() {
                let mut classes = e.classes.clone();
                classes.append(&mut top.classes);
                top.classes = classes;
            }
            for a in &e.attrs {
                if let Some(existing) = top
                    .attrs
                    .iter_mut()
                    .find(|x| x.name.eq_ignore_ascii_case(&a.name))
                {
                    *existing = a.clone();
                } else {
                    top.attrs.push(a.clone());
                }
            }
        }
    }
    if e.text.is_some()
        && let Some(first) = items.iter_mut().find_map(|it| match it {
            Item::Elem(el) => Some(el),
            _ => None,
        })
        && first.text.is_none()
    {
        first.text = e.text.clone();
    }
    if !e.children.is_empty()
        && let Some(path) = deepest_path(&items)
        && let Some(deepest) = elem_at_path(&mut items, &path)
    {
        deepest.children.extend(e.children.iter().cloned());
    }
    items
}

/// Distribute multi-line wrap text across a matching repetition: when the
/// tree contains an element or group repeated exactly `lines.len()` times,
/// split it into copies and place one line into the deepest element of each
/// copy. Returns the (possibly rewritten) tree and whether distribution
/// happened.
pub fn distribute_wrap(items: Vec<Item>, lines: &[String]) -> (Vec<Item>, bool) {
    let n = lines.len() as u32;
    if n < 2 {
        return (items, false);
    }
    let mut done = false;
    let items = distribute_items(items, lines, n, &mut done);
    (items, done)
}

fn distribute_items(items: Vec<Item>, lines: &[String], n: u32, done: &mut bool) -> Vec<Item> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Item::Elem(mut e) => {
                if contains_repeated(&e.children, n) {
                    // Prefer the deepest matching repetition.
                    e.children = distribute_items(e.children, lines, n, done);
                    out.push(Item::Elem(e));
                } else if matches_repetition(&e, n) {
                    *done = true;
                    e.times = None;
                    e.times_implicit = false;
                    for (i, line) in lines.iter().enumerate() {
                        let mut copy = e.clone();
                        // Preserve `$` numbering across the split copies.
                        copy.times = Some(1);
                        copy.times_base = i as u32 + 1;
                        if !replace_wrap_markers(&mut copy, line) {
                            set_deepest_text(&mut copy, line);
                        }
                        out.push(Item::Elem(copy));
                    }
                } else {
                    out.push(Item::Elem(e));
                }
            }
            Item::Group { items: g, mods } => {
                if contains_repeated(&g, n) {
                    out.push(Item::Group {
                        items: distribute_items(g, lines, n, done),
                        mods,
                    });
                } else if mods.times == Some(n) {
                    *done = true;
                    let mut mods = mods;
                    mods.times = None;
                    for line in lines {
                        let mut copy = g.clone();
                        if !replace_wrap_markers_items(&mut copy, line) {
                            set_deepest_text_items(&mut copy, line);
                        }
                        out.push(Item::Group {
                            items: copy,
                            mods: mods.clone(),
                        });
                    }
                } else {
                    out.push(Item::Group { items: g, mods });
                }
            }
        }
    }
    out
}

/// Does this element's repeater match the wrap line count? An implicit `*`
/// takes the line count.
fn matches_repetition(e: &Elem, n: u32) -> bool {
    e.times == Some(n) || (e.times_implicit && e.times == Some(1))
}

fn contains_repeated(items: &[Item], n: u32) -> bool {
    items.iter().any(|it| match it {
        Item::Elem(e) => matches_repetition(e, n) || contains_repeated(&e.children, n),
        Item::Group { items: g, mods } => mods.times == Some(n) || contains_repeated(g, n),
    })
}

/// Replace `$#` wrap markers in a subtree with the given line.
fn replace_wrap_markers(e: &mut Elem, line: &str) -> bool {
    let mut found = false;
    if let Some(t) = &mut e.text
        && t.contains("$#")
    {
        *t = t.replace("$#", line);
        found = true;
    }
    for a in &mut e.attrs {
        if let Some(v) = &mut a.value
            && v.contains("$#")
        {
            *v = v.replace("$#", line);
            found = true;
        }
    }
    for child in &mut e.children {
        match child {
            Item::Elem(ce) => {
                if replace_wrap_markers(ce, line) {
                    found = true;
                }
            }
            Item::Group { items, .. } => {
                if replace_wrap_markers_items(items, line) {
                    found = true;
                }
            }
        }
    }
    found
}

fn replace_wrap_markers_items(items: &mut [Item], line: &str) -> bool {
    let mut found = false;
    for it in items {
        match it {
            Item::Elem(e) => {
                if replace_wrap_markers(e, line) {
                    found = true;
                }
            }
            Item::Group { items: g, .. } => {
                if replace_wrap_markers_items(g, line) {
                    found = true;
                }
            }
        }
    }
    found
}

/// Insert the wrapped line into the deepest element of the subtree
/// (appending to existing text, like emmet.io's `insertText`).
fn set_deepest_text(e: &mut Elem, line: &str) {
    if e.children.is_empty() {
        match &mut e.text {
            Some(t) => t.push_str(line),
            None => e.text = Some(line.to_string()),
        }
        return;
    }
    set_deepest_text_items(&mut e.children, line);
}

fn set_deepest_text_items(items: &mut [Item], line: &str) {
    if let Some(path) = deepest_path(items)
        && let Some(d) = elem_at_path(items, &path)
    {
        match &mut d.text {
            Some(t) => t.push_str(line),
            None => d.text = Some(line.to_string()),
        }
    }
}

/// Path (item indices) to the deepest element in a tree: follow the last
/// child chain (emmet.io's `findDeepest`).
fn deepest_path(items: &[Item]) -> Option<Vec<usize>> {
    for (i, item) in items.iter().enumerate().rev() {
        match item {
            Item::Elem(e) => {
                if e.children.is_empty() {
                    return Some(vec![i]);
                }
                if let Some(mut path) = deepest_path(&e.children) {
                    let mut p = vec![i];
                    p.append(&mut path);
                    return Some(p);
                }
                return Some(vec![i]);
            }
            Item::Group { items: g, .. } => {
                if let Some(mut path) = deepest_path(g) {
                    path.insert(0, i);
                    return Some(path);
                }
            }
        }
    }
    None
}

fn elem_at_path<'a>(items: &'a mut [Item], path: &[usize]) -> Option<&'a mut Elem> {
    let (first, rest) = path.split_first()?;
    match items.get_mut(*first)? {
        Item::Elem(e) => {
            if rest.is_empty() {
                return Some(e);
            }
            elem_at_path(&mut e.children, rest)
        }
        Item::Group { items: g, .. } => elem_at_path(g, rest),
    }
}

/// Length of the run of consecutive inline items containing `index`.
fn run_length(inline: &[bool], index: usize) -> usize {
    let mut run = 1;
    let mut i = index;
    while i > 0 && inline[i - 1] {
        run += 1;
        i -= 1;
    }
    let mut j = index + 1;
    while j < inline.len() && inline[j] {
        run += 1;
        j += 1;
    }
    run
}

fn merge_group_mods(e: &Elem, mods: &GroupMods) -> Elem {
    let mut merged = e.clone();
    if mods.id.is_some() {
        merged.id = mods.id.clone();
    }
    let mut classes = mods.classes.clone();
    classes.extend(merged.classes.iter().cloned());
    merged.classes = classes;
    for a in &mods.attrs {
        if let Some(existing) = merged.attrs.iter_mut().find(|x| x.name == a.name) {
            *existing = a.clone();
        } else {
            merged.attrs.push(a.clone());
        }
    }
    merged
}

fn merge_group_mods_full(outer: &GroupMods, inner: &GroupMods) -> GroupMods {
    GroupMods {
        id: outer.id.clone().or_else(|| inner.id.clone()),
        classes: [outer.classes.as_slice(), inner.classes.as_slice()].concat(),
        attrs: [outer.attrs.as_slice(), inner.attrs.as_slice()].concat(),
        times: match (outer.times, inner.times) {
            (Some(a), Some(b)) => Some(a * b),
            (a, b) => a.or(b),
        },
    }
}

/// Substitute `$` numbering placeholders (`$`, `$$`, `$$$@-3`, …) in a value.
/// `${…}` field tokens and `$#` wrap markers are preserved verbatim.
fn substitute(s: &str, scope: Option<Scope>) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '$' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        // Preserve `${…}` field tokens.
        if chars.get(i + 1) == Some(&'{') {
            let start = i;
            i += 2;
            let mut depth = 1usize;
            while i < chars.len() {
                match chars[i] {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            out.extend(&chars[start..i]);
            continue;
        }
        // Preserve `$#` wrap markers.
        if chars.get(i + 1) == Some(&'#') {
            out.push_str("$#");
            i += 2;
            continue;
        }
        // Count the dollar run (placeholder width).
        let start = i;
        while i < chars.len() && chars[i] == '$' {
            i += 1;
        }
        let width = i - start;
        // Optional `@` modifiers: `@-`, `@3`, `@-3`.
        let mut base: Option<u32> = None;
        let mut desc: Option<bool> = None;
        if i < chars.len() && chars[i] == '@' {
            i += 1;
            if i < chars.len() && chars[i] == '-' {
                desc = Some(true);
                i += 1;
            }
            let mut digits = String::new();
            while i < chars.len() && chars[i].is_ascii_digit() {
                digits.push(chars[i]);
                i += 1;
            }
            if let Ok(v) = digits.parse() {
                base = Some(v);
            }
        }
        let Some(sc) = scope else {
            // No enclosing repetition: the placeholder expands to nothing.
            continue;
        };
        let value_base = base.unwrap_or(sc.base);
        let value_desc = desc.unwrap_or(sc.desc);
        let value = if value_desc {
            value_base + sc.n.saturating_sub(1).saturating_sub(sc.i)
        } else {
            value_base + sc.i
        };
        let mut s_value = value.to_string();
        while s_value.len() < width {
            s_value.insert(0, '0');
        }
        out.push_str(&s_value);
    }
    out
}
