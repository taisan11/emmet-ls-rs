//! Emmet abbreviation parser.
//!
//! Parses an abbreviation like `ul>li.item$*3` into a tree of
//! [`Item`]s (elements and groups) that the expander turns into markup.

/// A single attribute, e.g. `name` or `name="value"`.
#[derive(Debug, Clone, PartialEq)]
pub struct Attr {
    pub name: String,
    /// `None` means a value-less attribute (`[src]` renders `src=""` unless it
    /// is a boolean attribute or marked with `[disabled.]`).
    pub value: Option<String>,
    /// Explicit boolean marker (`[disabled.]`): render without a value.
    pub boolean: bool,
}

/// One element in the abbreviation.
#[derive(Debug, Clone)]
pub struct Elem {
    /// Raw element name as typed (may be an alias such as `input:text`).
    /// `None` means the tag should be resolved implicitly.
    pub name: Option<String>,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<Attr>,
    pub text: Option<String>,
    pub children: Vec<Item>,
    /// Explicit `/` marker: force a self-closing tag.
    pub self_close: bool,
    /// Multiplication, e.g. `*3`. `None` when not specified.
    pub times: Option<u32>,
    /// Implicit repeater `*` without a count (repeat count comes from wrap
    /// text lines, otherwise 1).
    pub times_implicit: bool,
    /// Numbering base from `*N@base`.
    pub times_base: u32,
    /// Descending numbering from `*N@-`.
    pub times_desc: bool,
    /// Trailing `+` (e.g. `ul+`), used for sibling-children aliases.
    pub dangling_plus: bool,
}

impl Default for Elem {
    fn default() -> Self {
        Elem {
            name: None,
            id: None,
            classes: Vec::new(),
            attrs: Vec::new(),
            text: None,
            children: Vec::new(),
            self_close: false,
            times: None,
            times_implicit: false,
            times_base: 1,
            times_desc: false,
            dangling_plus: false,
        }
    }
}

/// Modifiers that can be attached to a group: `(.row>.col)*2` etc.
#[derive(Debug, Clone, Default)]
pub struct GroupMods {
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<Attr>,
    pub times: Option<u32>,
}

#[derive(Debug, Clone)]
pub enum Item {
    Elem(Elem),
    Group {
        items: Vec<Item>,
        mods: GroupMods,
    },
}

/// Parse an abbreviation into top-level items.
pub fn parse(input: &str) -> Result<Vec<Item>, String> {
    let mut p = Parser {
        c: input.chars().collect(),
        i: 0,
    };
    let items = p.parse_list(true)?;
    if p.i < p.c.len() {
        return Err(format!("unexpected `{}` at {}", p.c[p.i], p.i));
    }
    Ok(items)
}

struct Parser {
    c: Vec<char>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }

    fn next(&mut self) -> Option<char> {
        let ch = self.peek();
        if ch.is_some() {
            self.i += 1;
        }
        ch
    }

    fn is_name_char(c: char) -> bool {
        c.is_alphanumeric() || matches!(c, '-' | '_' | ':')
    }

    /// Characters that terminate an id/class/text value.
    fn is_value_stop(c: char) -> bool {
        matches!(
            c,
            '>' | '+' | '^' | '(' | ')' | '[' | ']' | '{' | '}' | '*' | '/' | '#' | '.' | ' '
        ) || c.is_whitespace()
    }

    fn parse_list(&mut self, top: bool) -> Result<Vec<Item>, String> {
        let mut items: Vec<Item> = Vec::new();
        loop {
            match self.peek() {
                None => return Ok(items),
                // A stray `)` is tolerated at the top level so that the
                // climb-up operator can leave a group: `(a^b)+c`.
                Some(')') if top => {
                    self.next();
                    continue;
                }
                Some(')') => return Ok(items),
                Some('^') => {
                    self.next();
                    if top {
                        continue;
                    }
                    // Climb one level up: hand the rest back to the caller.
                    return Ok(items);
                }
                Some('+') => {
                    self.next();
                    // A dangling `+` (nothing follows) marks aliases like `ul+`.
                    match self.peek() {
                        None | Some(')') | Some('^') => {
                            if let Some(Item::Elem(e)) = items.last_mut() {
                                e.dangling_plus = true;
                            }
                            continue;
                        }
                        _ => continue,
                    }
                }
                Some('(') => {
                    self.next();
                    let inner = self.parse_list(false)?;
                    if self.peek() == Some(')') {
                        self.next();
                    }
                    let mut mods = GroupMods::default();
                    self.parse_modifiers(&mut GroupTarget::Group(&mut mods))?;
                    let mut group_items = inner;
                    // `(a)>b`: children of the group are rendered as
                    // siblings following the group contents.
                    if self.peek() == Some('>') {
                        self.next();
                        let kids = self.parse_list(false)?;
                        group_items.extend(kids);
                    }
                    items.push(Item::Group {
                        items: group_items,
                        mods,
                    });
                }
                Some(c)
                    if !Self::is_name_char(c) && !matches!(c, '#' | '.' | '[' | '{' | '!') =>
                {
                    return Err(format!("unexpected `{c}`"));
                }
                _ => {
                    let mut elem = self.parse_element()?;
                    if self.peek() == Some('>') {
                        self.next();
                        elem.children = self.parse_list(false)?;
                    }
                    items.push(Item::Elem(elem));
                }
            }
        }
    }

    fn parse_element(&mut self) -> Result<Elem, String> {
        let mut e = Elem {
            times_base: 1,
            ..Elem::default()
        };

        let mut name = String::new();
        // `!` (and runs of it: `!!!`) is a valid element name — it resolves
        // to registry snippets.
        if self.peek() == Some('!') {
            while self.peek() == Some('!') {
                name.push('!');
                self.next();
            }
        } else {
            while let Some(c) = self.peek() {
                if Self::is_name_char(c) {
                    name.push(c);
                    self.next();
                } else {
                    break;
                }
            }
        }
        e.name = if name.is_empty() { None } else { Some(name) };

        self.parse_modifiers(&mut GroupTarget::Elem(&mut e))?;
        Ok(e)
    }

    /// Parse the trailing modifiers: `#id`, `.class`, `[attrs]`, `{text}`,
    /// `*n`, `/`. Shared between elements and groups.
    fn parse_modifiers(&mut self, target: &mut GroupTarget<'_>) -> Result<(), String> {
        loop {
            match self.peek() {
                Some('#') => {
                    self.next();
                    let v = self.take_value();
                    if !v.is_empty() {
                        target.set_id(v);
                    }
                }
                Some('.') => {
                    self.next();
                    let v = self.take_value();
                    if !v.is_empty() {
                        target.push_class(v);
                    }
                }
                Some('[') => {
                    self.next();
                    target.set_attrs(self.parse_attrs()?);
                }
                Some('{') => {
                    self.next();
                    let v = self.take_until('}');
                    target.set_text(v);
                }
                Some('*') => {
                    self.next();
                    let (n, implicit, base, desc) = self.parse_multiplier()?;
                    target.set_times(n, implicit, base, desc);
                }
                Some('/') => {
                    self.next();
                    target.set_self_close();
                }
                _ => return Ok(()),
            }
        }
    }

    fn parse_multiplier(&mut self) -> Result<(u32, bool, u32, bool), String> {
        let mut digits = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                digits.push(c);
                self.next();
            } else {
                break;
            }
        }
        let implicit = digits.is_empty();
        let n: u32 = if implicit {
            1
        } else {
            digits.parse().map_err(|_| "invalid multiplier".to_string())?
        };
        let mut base = 1u32;
        let mut desc = false;
        // `*N@-`, `*N@5`, `*N@-5`
        if self.peek() == Some('@') {
            self.next();
            if self.peek() == Some('-') {
                desc = true;
                self.next();
            }
            let mut b = String::new();
            while let Some(c) = self.peek() {
                if c.is_ascii_digit() {
                    b.push(c);
                    self.next();
                } else {
                    break;
                }
            }
            if let Ok(v) = b.parse() {
                base = v;
            }
        }
        Ok((n, implicit, base, desc))
    }

    /// Read until a value-terminating character.
    fn take_value(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if Self::is_value_stop(c) {
                break;
            }
            out.push(c);
            self.next();
        }
        out
    }

    /// Read until `stop` (consumed) or end of input. Skips `${…}` field
    /// tokens so their `}` does not terminate the text.
    fn take_until(&mut self, stop: char) -> String {
        let mut out = String::new();
        while let Some(c) = self.next() {
            if c == '$' && self.peek() == Some('{') {
                // Copy the whole `${...}` token.
                out.push('$');
                let mut depth = 0usize;
                while let Some(c) = self.next() {
                    out.push(c);
                    if c == '{' {
                        depth += 1;
                    } else if c == '}' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                }
                continue;
            }
            if c == stop {
                break;
            }
            out.push(c);
        }
        out
    }

    fn parse_attrs(&mut self) -> Result<Vec<Attr>, String> {
        let mut attrs = Vec::new();
        loop {
            // Skip whitespace between attributes.
            while matches!(self.peek(), Some(c) if c.is_whitespace()) {
                self.next();
            }
            match self.peek() {
                None => return Err("unterminated attribute list".into()),
                Some(']') => {
                    self.next();
                    return Ok(attrs);
                }
                _ => {}
            }
            // Attribute name: everything up to `=`, whitespace or `]`.
            let mut name = String::new();
            while let Some(c) = self.peek() {
                if matches!(c, '=' | ']' | ' ') || c.is_whitespace() {
                    break;
                }
                name.push(c);
                self.next();
            }
            if name.is_empty() {
                // Nothing sensible here; consume one char to make progress.
                self.next();
                continue;
            }
            // Boolean attribute: `[disabled.]` (name with a trailing dot).
            let mut boolean = false;
            if name.ends_with('.') {
                name.pop();
                boolean = true;
            }
            let value = if self.peek() == Some('=') {
                self.next();
                match self.peek() {
                    Some(q @ ('"' | '\'')) => {
                        self.next();
                        Some(self.take_until(q))
                    }
                    _ => {
                        let v = self.take_attr_value();
                        Some(v)
                    }
                }
            } else {
                None
            };
            // A value of exactly `.` also marks a boolean attribute.
            let value = if value.as_deref() == Some(".") {
                boolean = true;
                None
            } else {
                value
            };
            attrs.push(Attr { name, value, boolean });
        }
    }

    fn take_attr_value(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c == ']' || c.is_whitespace() {
                break;
            }
            out.push(c);
            self.next();
        }
        out
    }
}

/// Helper so elements and groups share modifier parsing.
enum GroupTarget<'a> {
    Elem(&'a mut Elem),
    Group(&'a mut GroupMods),
}

impl GroupTarget<'_> {
    fn set_id(&mut self, v: String) {
        match self {
            GroupTarget::Elem(e) => e.id = Some(v),
            GroupTarget::Group(m) => m.id = Some(v),
        }
    }
    fn push_class(&mut self, v: String) {
        match self {
            GroupTarget::Elem(e) => e.classes.push(v),
            GroupTarget::Group(m) => m.classes.push(v),
        }
    }
    fn set_attrs(&mut self, v: Vec<Attr>) {
        match self {
            GroupTarget::Elem(e) => e.attrs = v,
            GroupTarget::Group(m) => m.attrs = v,
        }
    }
    fn set_text(&mut self, v: String) {
        if let GroupTarget::Elem(e) = self {
            e.text = Some(v);
        }
    }
    fn set_times(&mut self, n: u32, implicit: bool, base: u32, desc: bool) {
        match self {
            GroupTarget::Elem(e) => {
                e.times = Some(n);
                e.times_implicit = implicit;
                e.times_base = base;
                e.times_desc = desc;
            }
            GroupTarget::Group(m) => m.times = Some(n),
        }
    }
    fn set_self_close(&mut self) {
        if let GroupTarget::Elem(e) = self {
            e.self_close = true;
        }
    }
}
