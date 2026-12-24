//! Abbreviation extraction from editor text, following the behavior of
//! emmet.io's `extract-abbreviation` (backward scan with bracket stack,
//! HTML-tag boundary detection and auto-closed bracket lookahead).

use crate::emmet::Syntax;

pub struct Extracted {
    pub abbreviation: String,
    /// Byte offset (within the line) where the abbreviation starts.
    pub start: usize,
    /// Byte offset where the abbreviation (incl. auto-closed brackets) ends.
    pub end: usize,
}

/// Extract the abbreviation ending at `cursor` (a byte offset within `line`).
/// Returned offsets are relative to `line`.
pub fn extract(line: &str, cursor: usize, syntax: Syntax) -> Option<Extracted> {
    let cursor_rel = cursor.min(line.len());

    let chars: Vec<char> = line.chars().collect();
    // Byte offset of each char, plus the end.
    let mut rel: Vec<usize> = line.char_indices().map(|(i, _)| i).collect();
    rel.push(line.len());
    let byte_of = |i: usize| rel[i];

    let css = matches!(syntax, Syntax::Css);
    let pos0 = rel.iter().position(|&b| b >= cursor_rel).unwrap_or(chars.len());

    // Lookahead: skip auto-closed quotes/brackets right after the cursor
    // (markup only, like emmet.io).
    let mut pos = pos0;
    if !css {
        if matches!(chars.get(pos), Some('"') | Some('\'')) {
            pos += 1;
        }
        while matches!(chars.get(pos), Some(']') | Some('}') | Some(')')) {
            pos += 1;
        }
    }
    if pos == 0 {
        return None;
    }

    // Backward scan with a bracket stack.
    let mut stack: Vec<char> = Vec::new();
    let mut i = pos;
    while i > 0 {
        let ch = chars[i - 1];

        // Inside a `{…}` text node any character is respected.
        if stack.contains(&'}') {
            if ch == '}' {
                stack.push(ch);
                i -= 1;
                continue;
            }
            if ch != '{' {
                i -= 1;
                continue;
            }
        }

        if is_close_brace(ch, css) {
            stack.push(ch);
        } else if is_open_brace(ch, css) {
            if stack.pop() != Some(pair(ch)) {
                break;
            }
        } else if stack.contains(&']') || stack.contains(&'}') {
            // Inside an attribute set: respect all characters.
            i -= 1;
            continue;
        } else if (ch == '>' && closes_html_tag(&chars, i - 1)) || !is_abbrev_char(ch) {
            break;
        }

        i -= 1;
    }

    if i == pos {
        return None;
    }

    // Strip invalid leading operators (`>li`, `^p`, …).
    let mut start = i;
    while start < pos && matches!(chars[start], '*' | '+' | '>' | '^') {
        start += 1;
    }
    if start == pos {
        return None;
    }

    let abbreviation: String = chars[start..pos].iter().collect();

    // The abbreviation must start with a plausible character.
    let first = abbreviation.chars().next()?;
    let valid_start = if css {
        first.is_ascii_alphabetic() || matches!(first, '!' | '@' | '#' | '-') || (first == '-' )
    } else {
        let jsx = matches!(syntax, Syntax::Markup { profile: crate::emmet::Profile::Jsx });
        first.is_ascii_alphabetic()
            || matches!(first, '!' | '(' | '[' | '#' | '.')
            || (!jsx && first == '{')
    };
    if !valid_start {
        return None;
    }

    // Don't expand open tags being typed (`<div` → no completion).
    let prefix = &line[..cursor_rel.min(line.len())];
    if prefix.ends_with(&format!("<{abbreviation}")) {
        return None;
    }

    Some(Extracted {
        abbreviation,
        start: byte_of(start),
        end: byte_of(pos),
    })
}

/// Characters that may appear in an abbreviation (emmet.io's set).
fn is_abbrev_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "#.*:$-_!@%^+>/".contains(c)
}

fn is_close_brace(c: char, css: bool) -> bool {
    c == ')' || (!css && (c == ']' || c == '}'))
}

fn is_open_brace(c: char, css: bool) -> bool {
    c == '(' || (!css && (c == '[' || c == '{'))
}

fn pair(open: char) -> char {
    match open {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => open,
    }
}

/// Is `chars[gt]` a `>` that closes an HTML tag (`<div …>`, `</div>`)?
/// If so, the backward scan must stop there instead of treating `>` as the
/// child operator.
fn closes_html_tag(chars: &[char], gt: usize) -> bool {
    if chars.get(gt) != Some(&'>') {
        return false;
    }
    let Some(lt) = (0..gt).rev().find(|&i| chars[i] == '<') else {
        return false;
    };
    let inner = &chars[lt + 1..gt];
    if inner.is_empty() {
        return false;
    }
    let name = if inner[0] == '/' {
        if inner.len() < 2 {
            return false;
        }
        &inner[1..]
    } else {
        inner
    };
    name[0].is_ascii_alphabetic() && inner.iter().all(|&c| c != '<' && c != '>')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emmet::Profile;

    fn html(text: &str, cursor: usize) -> Option<Extracted> {
        extract(text, cursor, Syntax::Markup { profile: Profile::Html })
    }

    fn css(text: &str, cursor: usize) -> Option<Extracted> {
        extract(text, cursor, Syntax::Css)
    }

    #[test]
    fn simple() {
        let e = html("div", 3).unwrap();
        assert_eq!(e.abbreviation, "div");
        let e = html("  ul>li.item*3", 14).unwrap();
        assert_eq!(e.abbreviation, "ul>li.item*3");
        assert_eq!(e.start, 2);
        assert_eq!(e.end, 14);
    }

    #[test]
    fn stops_at_html_tags() {
        // After a closed tag only the trailing word is the abbreviation.
        let e = html("<div>div", 8).unwrap();
        assert_eq!(e.abbreviation, "div");
        let e = html("<ul><li>span", 12).unwrap();
        assert_eq!(e.abbreviation, "span");
        // Typing an open tag is not an abbreviation.
        assert!(html("<div", 4).is_none());
        // A comparison `>` is not a tag close; treated as operator.
        let e = html("x>div", 5).unwrap();
        assert_eq!(e.abbreviation, "x>div");
    }

    #[test]
    fn brackets_and_text() {
        let e = html("div[a=b]", 8).unwrap();
        assert_eq!(e.abbreviation, "div[a=b]");
        // Auto-closed `}` right after the cursor is included.
        let e = html("div{hello}", 9).unwrap();
        assert_eq!(e.abbreviation, "div{hello}");
        assert_eq!(e.end, 10); // includes the auto-closed `}`
        // Unclosed `{` without lookahead breaks at the brace.
        let e = html("div{hello", 9).unwrap();
        assert_eq!(e.abbreviation, "hello");
    }

    #[test]
    fn leading_operators_stripped() {
        let e = html("<div>>p", 7).unwrap();
        assert_eq!(e.abbreviation, "p");
        let e = html("<div>p", 6).unwrap();
        assert_eq!(e.abbreviation, "p");
    }

    #[test]
    fn css_extraction() {
        let e = css("body { m10", 10).unwrap();
        assert_eq!(e.abbreviation, "m10");
        // No bracket lookahead in stylesheet mode.
        let e = css("div { w100p", 11).unwrap();
        assert_eq!(e.abbreviation, "w100p");
    }

    #[test]
    fn offsets_are_line_relative() {
        // Server passes the line slice and a cursor relative to the line.
        let line = "  ul>li.item$*3";
        let e = html(line, 15).unwrap();
        assert_eq!(e.abbreviation, "ul>li.item$*3");
        assert_eq!((e.start, e.end), (2, 15));
    }
}
