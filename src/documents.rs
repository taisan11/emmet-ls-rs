//! In-memory text document store with LSP (UTF-16) position handling and a
//! lazily-built line index for fast position mapping on large documents.

use std::cell::{Cell, Ref, RefCell};
use std::collections::HashMap;

use async_lsp::lsp_types::{
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams, Position,
    TextDocumentContentChangeEvent, Url,
};

#[derive(Debug, Clone)]
pub struct Document {
    pub language_id: String,
    pub version: i32,
    pub text: String,
    /// Byte offset of each line start (lazily rebuilt after edits). `u32`
    /// halves the index size on large documents (limit: 4 GiB per document).
    line_starts: RefCell<Vec<u32>>,
    index_dirty: Cell<bool>,
    /// Whether the document contains a `<style` tag (computed with the index).
    has_style_tag: Cell<bool>,
}

impl Document {
    pub fn new(language_id: String, version: i32, text: String) -> Self {
        Document {
            language_id,
            version,
            text,
            line_starts: RefCell::new(Vec::new()),
            index_dirty: Cell::new(true),
            has_style_tag: Cell::new(false),
        }
    }

    /// Byte offsets of line starts (index 0 = 0).
    pub fn line_starts(&self) -> Ref<'_, Vec<u32>> {
        if self.index_dirty.get() {
            let mut starts = self.line_starts.borrow_mut();
            starts.clear();
            starts.push(0);
            for (i, b) in self.text.bytes().enumerate() {
                if b == b'\n' {
                    starts.push((i + 1).min(u32::MAX as usize) as u32);
                }
            }
            self.has_style_tag.set(self.text.contains("<style"));
            self.index_dirty.set(false);
        }
        self.line_starts.borrow()
    }

    pub fn mark_dirty(&mut self) {
        self.index_dirty.set(true);
    }

    /// Byte offset of an LSP position (UTF-16 based line/character).
    pub fn offset_at(&self, pos: Position) -> usize {
        let starts = self.line_starts();
        offset_at_indexed(&self.text, &starts, pos)
    }

    /// LSP position of a byte offset.
    pub fn position_at(&self, offset: usize) -> Position {
        let starts = self.line_starts();
        position_at_indexed(&self.text, &starts, offset)
    }

    /// Byte offsets of the line containing `offset`: (line_start, line_end).
    pub fn line_bounds(&self, offset: usize) -> (usize, usize) {
        let starts = self.line_starts();
        line_bounds_indexed(&self.text, &starts, offset)
    }

    /// Is `offset` inside a `<style>…</style>` block? Fast path: documents
    /// without any `<style` tag skip the scan entirely.
    pub fn inside_style(&self, offset: usize) -> bool {
        let _ = self.line_starts();
        if !self.has_style_tag.get() {
            return false;
        }
        inside_style(&self.text, offset)
    }
}

#[derive(Default)]
pub struct Documents {
    inner: HashMap<Url, Document>,
}

impl Documents {
    pub fn get(&self, uri: &Url) -> Option<&Document> {
        self.inner.get(uri)
    }

    pub fn did_open(&mut self, params: DidOpenTextDocumentParams) {
        let td = params.text_document;
        self.did_open_parts(td.uri, td.language_id, td.version, td.text);
    }

    /// Open a document from its parts (lets callers move the text in without
    /// an extra copy).
    pub fn did_open_parts(&mut self, uri: Url, language_id: String, version: i32, text: String) {
        self.inner
            .insert(uri, Document::new(language_id, version, text));
    }

    pub fn did_change(&mut self, params: DidChangeTextDocumentParams) {
        let td = params.text_document;
        self.did_change_parts(td.uri, td.version, params.content_changes);
    }

    /// Apply changes from their parts.
    pub fn did_change_parts(
        &mut self,
        uri: Url,
        version: i32,
        changes: Vec<TextDocumentContentChangeEvent>,
    ) {
        let Some(doc) = self.inner.get_mut(&uri) else {
            return;
        };
        doc.version = version;
        for change in changes {
            apply_change(doc, change);
        }
        doc.mark_dirty();
    }

    pub fn did_close(&mut self, params: DidCloseTextDocumentParams) {
        self.inner.remove(&params.text_document.uri);
    }
}

fn apply_change(doc: &mut Document, change: TextDocumentContentChangeEvent) {
    match change.range {
        // Full replacement.
        None => doc.text = change.text,
        Some(range) => {
            let start = doc.offset_at(range.start);
            let end = doc.offset_at(range.end);
            if start > doc.text.len() || end > doc.text.len() || start > end {
                return;
            }
            doc.text.replace_range(start..end, &change.text);
            doc.mark_dirty();
        }
    }
}

/// Byte offset of an LSP position using a line-start index.
pub fn offset_at_indexed(text: &str, line_starts: &[u32], pos: Position) -> usize {
    let line = pos.line as usize;
    let Some(&line_start) = line_starts.get(line) else {
        return text.len();
    };
    let line_start = line_start as usize;
    let mut units = 0u32;
    let mut byte = line_start;
    for c in text[line_start..].chars() {
        if c == '\n' || units >= pos.character {
            return byte;
        }
        units += c.len_utf16() as u32;
        byte += c.len_utf8();
    }
    byte.min(text.len())
}

/// LSP position of a byte offset using a line-start index.
pub fn position_at_indexed(text: &str, line_starts: &[u32], offset: usize) -> Position {
    let offset = offset.min(text.len());
    let offset_u32 = offset.min(u32::MAX as usize) as u32;
    // Find the last line start <= offset.
    let line = line_starts.partition_point(|&s| s <= offset_u32).saturating_sub(1);
    let line_start = line_starts.get(line).map(|&s| s as usize).unwrap_or(0);
    let mut units = 0u32;
    for c in text[line_start..offset].chars() {
        units += c.len_utf16() as u32;
    }
    Position {
        line: line as u32,
        character: units,
    }
}

/// Byte offsets of the line containing `offset` using a line-start index.
pub fn line_bounds_indexed(text: &str, line_starts: &[u32], offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let offset_u32 = offset.min(u32::MAX as usize) as u32;
    let line = line_starts.partition_point(|&s| s <= offset_u32).saturating_sub(1);
    let start = line_starts.get(line).map(|&s| s as usize).unwrap_or(0);
    let end = line_starts
        .get(line + 1)
        .map(|&next| (next as usize).saturating_sub(1))
        .unwrap_or(text.len());
    (start, end.min(text.len()))
}

/// Byte offset of an LSP position (UTF-16 based line/character).
/// Convenience version without a prebuilt index (scans from the start).
pub fn offset_at(text: &str, pos: Position) -> usize {
    let starts = build_line_starts(text);
    offset_at_indexed(text, &starts, pos)
}

/// LSP position of a byte offset (convenience version).
pub fn position_at(text: &str, offset: usize) -> Position {
    let starts = build_line_starts(text);
    position_at_indexed(text, &starts, offset)
}

/// Byte offsets of the line containing `offset` (convenience version).
pub fn line_bounds(text: &str, offset: usize) -> (usize, usize) {
    let starts = build_line_starts(text);
    line_bounds_indexed(text, &starts, offset)
}

fn build_line_starts(text: &str) -> Vec<u32> {
    let mut starts = vec![0];
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            starts.push((i + 1).min(u32::MAX as usize) as u32);
        }
    }
    starts
}

/// Is the offset inside an unfinished tag (`<div class="…` with no `>` yet)?
pub fn inside_tag(text: &str, offset: usize) -> bool {
    let head = &text[..offset.min(text.len())];
    let Some(lt) = head.rfind('<') else {
        return false;
    };
    // Only real tags: `<x`, `</x`, `<!x`.
    let after = head[lt + 1..].chars().next();
    if !after.is_some_and(|c| c.is_alphabetic() || c == '/' || c == '!') {
        return false;
    }
    // A `>` after `<` closes the tag before the cursor.
    !head[lt..].contains('>')
}

/// Is the offset inside a `<style>…</style>` block (CSS context)?
pub fn inside_style(text: &str, offset: usize) -> bool {
    let head = &text[..offset.min(text.len())];
    // Inside a style block iff the last `<style` comes after the last `</style`.
    let Some(open) = head.rfind("<style") else {
        return false;
    };
    if let Some(close) = head.rfind("</style")
        && close > open
    {
        return false;
    }
    // Must be a real `<style` tag (followed by space, `>`, …), and the tag
    // itself must be closed before the cursor.
    let rest = &head[open + 6..];
    let next = rest.chars().next();
    let valid_open = next.is_none_or(|c| c == ' ' || c == '>' || c == '\t' || c == '\n');
    valid_open && rest.contains('>')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets() {
        let text = "hello\n日本語 text\nend";
        assert_eq!(offset_at(text, Position { line: 0, character: 0 }), 0);
        assert_eq!(offset_at(text, Position { line: 0, character: 5 }), 5);
        assert_eq!(offset_at(text, Position { line: 1, character: 0 }), 6);
        // CJK chars are 3 bytes but 1 UTF-16 unit each.
        assert_eq!(offset_at(text, Position { line: 1, character: 3 }), 15);
        assert_eq!(offset_at(text, Position { line: 1, character: 6 }), 18);
        // Character beyond line end clamps to the newline.
        assert_eq!(offset_at(text, Position { line: 1, character: 99 }), 20);
        // Line beyond end clamps to end of text.
        assert_eq!(offset_at(text, Position { line: 99, character: 0 }), text.len());

        assert_eq!(position_at(text, 0), Position { line: 0, character: 0 });
        assert_eq!(position_at(text, 15), Position { line: 1, character: 3 });
        assert_eq!(position_at(text, 18), Position { line: 1, character: 6 });
        // Astral plane char: 4 bytes, 2 UTF-16 units.
        let emoji = "𝕏x";
        assert_eq!(position_at(emoji, 4), Position { line: 0, character: 2 });
        assert_eq!(offset_at(emoji, Position { line: 0, character: 1 }), 4);
        assert_eq!(offset_at(emoji, Position { line: 0, character: 2 }), 4);
    }

    #[test]
    fn indexed_roundtrip() {
        let mut doc = Document::new("html".into(), 1, "a\nbb\nccc\n".into());
        assert_eq!(doc.offset_at(Position { line: 2, character: 1 }), 6);
        assert_eq!(doc.position_at(6), Position { line: 2, character: 1 });
        assert_eq!(doc.line_bounds(6), (5, 8));
        // Edits invalidate the index.
        doc.text = "a\nbb\ncccc\n".into();
        doc.mark_dirty();
        assert_eq!(doc.offset_at(Position { line: 2, character: 3 }), 8);
        assert_eq!(doc.position_at(8), Position { line: 2, character: 3 });
    }

    #[test]
    fn context_checks() {
        assert!(inside_tag("<div class=\"a", 13));
        assert!(!inside_tag("<div>di", 7));
        assert!(!inside_tag("a < b", 4));
        assert!(inside_style("<style>\n", 8));
        assert!(inside_style("<style>\np{", 10));
        assert!(!inside_style("<style></style>\np", 15));
        assert!(!inside_style("body {", 6));
        // Inside the opening tag itself is not yet style content.
        assert!(!inside_style("<style type=\"text/css\">", 10));
        assert!(inside_style("<style type=\"text/css\">\np {", 28));
        assert!(!inside_style("<style>\np{}</style>\nq {", 20));
    }
}
