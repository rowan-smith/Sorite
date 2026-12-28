//! Deterministic semantic answers (`--semantic`).
//!
//! - completion: every `fn NAME` in open documents whose name starts with
//!   the word before the caret, replacing that word (UTF-16 ranges);
//!   `HashMap` gains a `use` import, but only through `completionItem/resolve`;
//!   `snippet_call` is a snippet; `both_ranges` uses an insert/replace edit;
//!   a document containing `MALFORMED_EDIT` gets an item whose edit is off
//!   the document, and `OVERLAP_EDIT` one whose additional edit overlaps;
//! - hover / signatureHelp: the `fn` declaration of the word (or of the call
//!   around the caret, with the active parameter);
//! - references: whole-word occurrences in all open documents (the
//!   asked file is read from disk when this server has not opened it);
//! - formatting: removes trailing spaces (`BAD_FORMAT` adds overlapping edits);
//! - prepareRename / rename: the word, versioned edits in every open document;
//! - workspace/symbol: every `fn NAME` in open documents whose name
//!   contains the query (case-insensitive); the query `dep` also returns a
//!   symbol in a file outside any workspace and one with a non-file URI;
//! - codeAction: on an `ERROR` diagnostic, a quick fix with an edit, one that
//!   needs `codeAction/resolve`, a command-only action and a disabled one.
//! - semanticTokens/full(/delta): `fn`/`let` keywords, the names after them
//!   (function, variable); deltas are one edit replacing the changed middle
//!   (`BAD_DELTA` in the text sends an out-of-range edit); an unknown
//!   previous result gets the whole set.

use std::collections::HashMap;
use std::sync::Mutex;

/// The last token set sent per document (result id, data), for deltas.
type TokenStore = HashMap<String, (u64, Vec<u32>)>;
static TOKENS: Mutex<Option<TokenStore>> = Mutex::new(None);
static NEXT_RESULT: Mutex<u64> = Mutex::new(0);

fn token_data(doc: &Document) -> Vec<u32> {
    // Types: 0 function, 1 variable, 2 keyword.
    let mut out = Vec::new();
    let (mut last_line, mut last_start) = (0u32, 0u32);
    let mut push = |line: u32, start: u32, len: u32, ty: u32| {
        let delta_line = line - last_line;
        let delta_start = if delta_line == 0 {
            start - last_start
        } else {
            start
        };
        out.extend([delta_line, delta_start, len, ty, 0]);
        (last_line, last_start) = (line, start);
    };
    for (n, line) in doc.text().lines().enumerate() {
        for (kw, ty) in [("fn ", 0), ("let ", 1)] {
            if let Some(at) = line.find(kw) {
                let col = line[..at].encode_utf16().count() as u32;
                push(n as u32, col, kw.len() as u32 - 1, 2);
                let name: String = line[at + kw.len()..]
                    .chars()
                    .take_while(|c| is_word(*c))
                    .collect();
                if !name.is_empty() {
                    let start = line[..at + kw.len()].encode_utf16().count() as u32;
                    push(n as u32, start, name.encode_utf16().count() as u32, ty);
                }
            }
        }
    }
    out
}

use ide_text::{Document, Utf16Position};
use serde_json::{Value, json};

pub struct Open {
    pub doc: Document,
    pub version: i64,
}

pub fn capabilities() -> Value {
    json!({
        "completionProvider": { "triggerCharacters": ["."], "resolveProvider": true },
        "hoverProvider": true,
        "signatureHelpProvider": { "triggerCharacters": ["(", ","] },
        "referencesProvider": true,
        "documentFormattingProvider": true,
        "documentRangeFormattingProvider": true,
        "renameProvider": { "prepareProvider": true },
        "codeActionProvider": { "resolveProvider": true },
        "workspaceSymbolProvider": true,
        "documentSymbolProvider": true,
        "documentHighlightProvider": true,
        "semanticTokensProvider": {
            "legend": { "tokenTypes": ["function", "variable", "keyword"], "tokenModifiers": [] },
            "full": { "delta": true },
        },
        "foldingRangeProvider": true,
        "implementationProvider": true,
        "codeLensProvider": { "resolveProvider": true },
        "callHierarchyProvider": true,
        "typeHierarchyProvider": true,
        "inlayHintProvider": true,
        "selectionRangeProvider": true,
        "workspace": { "fileOperations": {
            "willRename": { "filters": [ { "pattern": { "glob": "**/*.rs", "matches": "file" } } ] },
            "didRename": { "filters": [ { "pattern": { "glob": "**/*.rs", "matches": "file" } } ] },
        } },
    })
}

fn pos(doc: &Document, offset: usize) -> Value {
    let p = doc.char_to_utf16(offset);
    json!({ "line": p.line, "character": p.character })
}

fn range(doc: &Document, start: usize, end: usize) -> Value {
    json!({ "start": pos(doc, start), "end": pos(doc, end) })
}

fn at(doc: &Document, params: &Value) -> usize {
    let p = &params["position"];
    doc.utf16_to_char(Utf16Position {
        line: p["line"].as_u64().unwrap_or(0) as u32,
        character: p["character"].as_u64().unwrap_or(0) as u32,
    })
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `fn NAME(params)` declarations in sorted document order.
fn functions(docs: &HashMap<String, Open>) -> Vec<(String, String)> {
    let mut uris: Vec<&String> = docs.keys().collect();
    uris.sort();
    let mut out = Vec::new();
    for uri in uris {
        let text = docs[uri].doc.text();
        for (i, _) in text.match_indices("fn ") {
            let rest = &text[i + 3..];
            let name: String = rest.chars().take_while(|c| is_word(*c)).collect();
            if name.is_empty() {
                continue;
            }
            let params = rest[name.len()..]
                .strip_prefix('(')
                .and_then(|r| r.split(')').next())
                .unwrap_or("")
                .to_owned();
            if !out.iter().any(|(n, _): &(String, String)| *n == name) {
                out.push((name, params));
            }
        }
    }
    out
}

fn word_at(doc: &Document, offset: usize) -> (usize, usize) {
    let text: Vec<char> = doc.text().chars().collect();
    let mut start = offset.min(text.len());
    while start > 0 && is_word(text[start - 1]) {
        start -= 1;
    }
    let mut end = offset.min(text.len());
    while end < text.len() && is_word(text[end]) {
        end += 1;
    }
    (start, end)
}

/// The text of a `file://` URI read from disk.
fn from_disk(uri: &str) -> Option<Document> {
    let uri: ide_languages::lsp::lsp_types::Uri = uri.parse().ok()?;
    let path = ide_languages::lsp::uri_to_path(&uri)?;
    std::fs::read_to_string(path)
        .ok()
        .map(|t| Document::from_text(&t))
}

pub fn handle(method: &str, params: &Value, docs: &HashMap<String, Open>) -> Option<Value> {
    let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
    let open = docs.get(uri);
    Some(match method {
        // `mod OLD;` becomes `mod NEW;` in every open document.
        "workspace/willRenameFiles" => {
            let stem = |u: &str| {
                u.rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches(".rs")
                    .to_owned()
            };
            let mut changes = serde_json::Map::new();
            for file in params["files"].as_array().into_iter().flatten() {
                let old = stem(file["oldUri"].as_str().unwrap_or_default());
                let new = stem(file["newUri"].as_str().unwrap_or_default());
                let needle = format!("mod {old};");
                let mut uris: Vec<&String> = docs.keys().collect();
                uris.sort();
                for u in uris {
                    let doc = &docs[u].doc;
                    let text = doc.text();
                    let edits: Vec<Value> = text
                        .match_indices(&needle)
                        .map(|(i, _)| {
                            let start = text[..i].chars().count() + 4;
                            json!({ "range": range(doc, start, start + old.chars().count()), "newText": new })
                        })
                        .collect();
                    if !edits.is_empty() {
                        changes.insert(u.clone(), Value::Array(edits));
                    }
                }
            }
            if changes.is_empty() {
                Value::Null
            } else {
                json!({ "changes": changes })
            }
        }
        "textDocument/completion" => {
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let caret = at(doc, params);
            let (start, _) = word_at(doc, caret);
            let prefix = doc.slice_to_string(start..caret).to_lowercase();
            let edit_range = range(doc, start, caret);
            let mut items: Vec<Value> = functions(docs)
                .into_iter()
                .filter(|(name, _)| name.to_lowercase().starts_with(&prefix))
                .map(|(name, params)| {
                    json!({
                        "label": name,
                        "kind": 3,
                        "detail": format!("fn {name}({params})"),
                        "sortText": name,
                        "textEdit": { "range": edit_range, "newText": name },
                    })
                })
                .collect();
            let mut special = |label: &str, item: Value| {
                if label.to_lowercase().starts_with(&prefix) {
                    items.push(item);
                }
            };
            special(
                "HashMap",
                json!({ "label": "HashMap", "kind": 7, "detail": "struct",
                        "textEdit": { "range": edit_range, "newText": "HashMap" },
                        "data": { "import": true } }),
            );
            special(
                "snippet_call",
                json!({ "label": "snippet_call", "kind": 15, "insertTextFormat": 2,
                        "textEdit": { "range": edit_range, "newText": "snippet_call(${1:arg})$0" } }),
            );
            let (_, word_end) = word_at(doc, caret);
            special(
                "both_ranges",
                json!({ "label": "both_ranges", "kind": 6,
                        "textEdit": { "newText": "both_ranges",
                                      "insert": edit_range,
                                      "replace": range(doc, start, word_end) } }),
            );
            let text = doc.text();
            if text.contains("MALFORMED_EDIT") {
                items.push(json!({ "label": "malformed", "textEdit": {
                    "range": { "start": { "line": 100000, "character": 0 },
                               "end": { "line": 100000, "character": 1 } },
                    "newText": "x" } }));
            }
            if text.contains("OVERLAP_EDIT") {
                items.push(json!({ "label": "overlapping",
                    "textEdit": { "range": edit_range, "newText": "overlapping" },
                    "additionalTextEdits": [ { "range": edit_range, "newText": "y" } ] }));
            }
            json!({ "isIncomplete": false, "items": items })
        }
        "completionItem/resolve" => {
            let mut item = params.clone();
            let label = item["label"].as_str().unwrap_or_default().to_owned();
            item["documentation"] =
                json!({ "kind": "markdown", "value": format!("Docs for **{label}**") });
            if item["data"]["import"].as_bool() == Some(true) {
                // Only documents that lack the import get it.
                let has = docs
                    .values()
                    .any(|o| o.doc.text().contains("use std::collections::HashMap;"));
                if !has {
                    item["additionalTextEdits"] = json!([{
                        "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                        "newText": "use std::collections::HashMap;\n",
                    }]);
                }
            }
            item
        }
        "textDocument/documentSymbol" => {
            // `fn` and `mod` lines; indented ones are children of the last
            // unindented symbol, which spans to its closing `}` line.
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let text = doc.text();
            let mut top: Vec<Value> = Vec::new();
            let mut offset = 0usize;
            for line in text.split_inclusive('\n') {
                let chars = line.chars().count();
                let trimmed = line.trim_start();
                let indent = line.chars().count() - trimmed.chars().count();
                let found = ["fn ", "mod "]
                    .iter()
                    .find(|k| trimmed.starts_with(**k))
                    .map(|k| (k.len(), if *k == "fn " { 12 } else { 2 }));
                if let Some((skip, kind)) = found {
                    let name: String = trimmed[skip..]
                        .chars()
                        .take_while(|c| is_word(*c))
                        .collect();
                    let start = offset + indent + skip;
                    let line_end = offset + line.trim_end_matches('\n').chars().count();
                    let symbol = json!({
                        "name": name, "kind": kind,
                        "range": range(doc, offset + indent, line_end),
                        "selectionRange": range(doc, start, start + name.chars().count()),
                        "children": [],
                    });
                    match top.last_mut() {
                        Some(parent) if indent > 0 => {
                            parent["children"].as_array_mut().unwrap().push(symbol)
                        }
                        _ => top.push(symbol),
                    }
                } else if line.starts_with('}')
                    && let Some(parent) = top.last_mut()
                {
                    parent["range"]["end"] = pos(doc, offset + 1);
                }
                offset += chars;
            }
            Value::Array(top)
        }
        "textDocument/semanticTokens/full" | "textDocument/semanticTokens/full/delta" => {
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let data = token_data(doc);
            let id = {
                let mut next = NEXT_RESULT.lock().unwrap();
                *next += 1;
                *next
            };
            let mut store = TOKENS.lock().unwrap();
            let store = store.get_or_insert_with(HashMap::new);
            let previous = params["previousResultId"]
                .as_str()
                .and_then(|p| p.parse::<u64>().ok());
            let answer = match (method.ends_with("delta"), store.get(uri), previous) {
                (true, Some((last, old)), Some(p)) if *last == p => {
                    if doc.text().contains("BAD_DELTA") {
                        json!({ "resultId": id.to_string(),
                                "edits": [{ "start": old.len() + 5, "deleteCount": 1, "data": [] }] })
                    } else {
                        let prefix = old.iter().zip(&data).take_while(|(a, b)| a == b).count();
                        let max_suffix = old.len().min(data.len()) - prefix;
                        let suffix = old
                            .iter()
                            .rev()
                            .zip(data.iter().rev())
                            .take(max_suffix)
                            .take_while(|(a, b)| a == b)
                            .count();
                        json!({ "resultId": id.to_string(), "edits": [{
                            "start": prefix,
                            "deleteCount": old.len() - prefix - suffix,
                            "data": data[prefix..data.len() - suffix],
                        }] })
                    }
                }
                _ => json!({ "resultId": id.to_string(), "data": data }),
            };
            store.insert(uri.to_owned(), (id, data));
            answer
        }
        // A lens per `fn NAME` (resolved later to "N references", the
        // calls `NAME(`); `fn main` also gets a resolved run lens with a
        // server command.
        "textDocument/codeLens" => {
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let text = doc.text();
            let mut out = Vec::new();
            for (i, _) in text.match_indices("fn ") {
                let name: String = text[i + 3..].chars().take_while(|c| is_word(*c)).collect();
                let c = text[..i].chars().count();
                let r = range(doc, c, c + 2);
                out.push(json!({ "range": r, "data": { "uri": uri, "name": name } }));
                if name == "main" {
                    out.push(json!({ "range": r, "command": {
                        "title": "$(play) Run", "command": "rust-analyzer.runSingle", "arguments": [] } }));
                }
            }
            Value::Array(out)
        }
        "codeLens/resolve" => {
            let data = &params["data"];
            let (uri, name) = (
                data["uri"].as_str().unwrap_or_default(),
                data["name"].as_str().unwrap_or_default(),
            );
            let Some(Open { doc, .. }) = docs.get(uri) else {
                return Some(params.clone());
            };
            let text = doc.text();
            let needle = format!("{name}(");
            let calls: Vec<Value> = text
                .match_indices(&needle)
                .filter(|(i, _)| !text[..*i].ends_with("fn "))
                .map(|(i, _)| {
                    let c = text[..i].chars().count();
                    json!({ "uri": uri, "range": range(doc, c, c + name.chars().count()) })
                })
                .collect();
            let mut lens = params.clone();
            lens["command"] = json!({
                "title": format!("{} references", calls.len()),
                "command": "editor.action.showReferences",
                "arguments": [uri, params["range"]["start"], calls],
            });
            lens
        }
        // Implementations of NAME: every `impl NAME for X` line.
        "textDocument/implementation" => {
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let (start, end) = word_at(doc, at(doc, params));
            let word = doc.slice_to_string(start..end);
            let text = doc.text();
            let needle = format!("impl {word} for ");
            let out: Vec<Value> = text
                .match_indices(&needle)
                .map(|(i, _)| {
                    let c = text[..i].chars().count();
                    json!({ "uri": uri, "range": range(doc, c, c + needle.chars().count() - 5) })
                })
                .collect();
            Value::Array(out)
        }
        // Call and type hierarchy over `fn` names in this document: the
        // item is the word at the caret; callers are `fn`s whose line calls
        // it, callees are words followed by `(` on its own line; a type's
        // supertypes are the X in `impl X for TYPE`, subtypes the reverse.
        "textDocument/prepareCallHierarchy" | "textDocument/prepareTypeHierarchy" => {
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let (start, end) = word_at(doc, at(doc, params));
            if start == end {
                return Some(Value::Null);
            }
            let name = doc.slice_to_string(start..end);
            json!([{ "name": name, "kind": 12, "uri": uri,
                     "range": range(doc, start, end), "selectionRange": range(doc, start, end) }])
        }
        "callHierarchy/incomingCalls"
        | "callHierarchy/outgoingCalls"
        | "typeHierarchy/supertypes"
        | "typeHierarchy/subtypes" => {
            let item = &params["item"];
            let item_uri = item["uri"].as_str().unwrap_or_default();
            let name = item["name"].as_str().unwrap_or_default().to_owned();
            let Some(Open { doc, .. }) = docs.get(item_uri) else {
                return Some(Value::Null);
            };
            let text = doc.text();
            let mut out = Vec::new();
            let mut offset = 0usize;
            let mut current_fn: Option<(String, usize)> = None;
            for line in text.split_inclusive('\n') {
                let chars = line.chars().count();
                if let Some(at) = line.find("fn ") {
                    let n: String = line[at + 3..].chars().take_while(|c| is_word(*c)).collect();
                    let c = offset + line[..at + 3].chars().count();
                    current_fn = Some((n, c));
                }
                let item_at = |n: &str, c: usize| {
                    json!({ "name": n, "kind": 12, "uri": item_uri,
                            "range": range(doc, c, c + n.chars().count()),
                            "selectionRange": range(doc, c, c + n.chars().count()) })
                };
                match method {
                    "callHierarchy/incomingCalls" => {
                        if let (Some(i), Some((caller, c))) =
                            (line.find(&format!("{name}(")), &current_fn)
                            && !line.contains(&format!("fn {name}("))
                        {
                            let call = offset + line[..i].chars().count();
                            out.push(json!({ "from": item_at(caller, *c),
                                             "fromRanges": [range(doc, call, call + name.chars().count())] }));
                        }
                    }
                    "callHierarchy/outgoingCalls" => {
                        if current_fn.as_ref().is_some_and(|(n, _)| *n == name)
                            && !line.contains("fn ")
                        {
                            for (i, _) in line.match_indices('(') {
                                let callee: String = line[..i]
                                    .chars()
                                    .rev()
                                    .take_while(|c| is_word(*c))
                                    .collect::<Vec<_>>()
                                    .into_iter()
                                    .rev()
                                    .collect();
                                if let Some(def) = text.find(&format!("fn {callee}(")) {
                                    let c = text[..def + 3].chars().count();
                                    out.push(
                                        json!({ "to": item_at(&callee, c), "fromRanges": [] }),
                                    );
                                }
                            }
                        }
                    }
                    _ => {
                        let sub = method.ends_with("subtypes");
                        if let Some(i) = line.find("impl ") {
                            let rest = &line[i + 5..];
                            if let Some((a, b)) = rest.split_once(" for ") {
                                let b: String = b.chars().take_while(|c| is_word(*c)).collect();
                                let (this, other) = if sub {
                                    (a, b.as_str())
                                } else {
                                    (b.as_str(), a)
                                };
                                if this == name {
                                    let col = if sub {
                                        rest.len() - rest.trim_start_matches(a).len() + a.len() + 5
                                    } else {
                                        0
                                    };
                                    let c = offset + line[..i + 5 + col].chars().count();
                                    out.push(item_at(other, c));
                                }
                            }
                        }
                    }
                }
                offset += chars;
            }
            Value::Array(out)
        }
        "textDocument/selectionRange" => {
            // Per position: the character after it, its word, its line,
            // the document. The first step is smaller than any syntax
            // node, so a test can tell the server's answer from the tree's.
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let total = doc.len_chars();
            let mut out = Vec::new();
            for p in params["positions"].as_array().into_iter().flatten() {
                let offset = at(doc, &json!({ "position": p }));
                let (ws, we) = word_at(doc, offset);
                let line = doc.char_to_position(offset).line;
                let ls = doc.position_to_char(ide_text::TextPosition::new(line, 0));
                let le = doc.position_to_char(ide_text::TextPosition::new(line + 1, 0));
                let chain = [
                    (offset, (offset + 1).min(total)),
                    (ws, we),
                    (ls, le),
                    (0, total),
                ];
                let mut node = Value::Null;
                for (start, end) in chain.into_iter().rev() {
                    node = if node.is_null() {
                        json!({ "range": range(doc, start, end) })
                    } else {
                        json!({ "range": range(doc, start, end), "parent": node })
                    };
                }
                out.push(node);
            }
            Value::Array(out)
        }
        "textDocument/foldingRange" => {
            // Each line ending in `{` folds to its matching `}` line.
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let text = doc.text();
            let mut open_lines = Vec::new();
            let mut out = Vec::new();
            for (n, line) in text.lines().enumerate() {
                if line.trim_end().ends_with('{') {
                    open_lines.push(n);
                }
                if line.trim_start().starts_with('}')
                    && let Some(start) = open_lines.pop()
                    && n > start
                {
                    out.push(json!({ "startLine": start, "endLine": n }));
                }
            }
            Value::Array(out)
        }
        "textDocument/inlayHint" => {
            // `let name = ` gets a `: i32` type hint after the name, within
            // the asked range.
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let r = &params["range"];
            let line_of = |p: &Value| p["line"].as_u64().unwrap_or(0) as usize;
            let (first, last) = (line_of(&r["start"]), line_of(&r["end"]));
            let mut out = Vec::new();
            for (n, line) in doc.text().lines().enumerate() {
                if n < first || n > last {
                    continue;
                }
                if let Some(at) = line.find("let ") {
                    let name: String = line[at + 4..].chars().take_while(|c| is_word(*c)).collect();
                    let col = line[..at + 4].encode_utf16().count() + name.encode_utf16().count();
                    out.push(json!({
                        "position": { "line": n, "character": col },
                        "label": [{ "value": ": " }, { "value": "i32" }],
                        "kind": 1,
                    }));
                }
            }
            Value::Array(out)
        }
        "textDocument/documentHighlight" => {
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let (start, end) = word_at(doc, at(doc, params));
            if start == end {
                return Some(Value::Null);
            }
            let word = doc.slice_to_string(start..end);
            let chars: Vec<char> = doc.text().chars().collect();
            let wlen = word.chars().count();
            let mut out = Vec::new();
            let mut i = 0;
            while i + wlen <= chars.len() {
                let hit = chars[i..i + wlen].iter().copied().eq(word.chars())
                    && (i == 0 || !is_word(chars[i - 1]))
                    && chars.get(i + wlen).is_none_or(|c| !is_word(*c));
                if hit {
                    let after: String = chars[i + wlen..].iter().take(3).collect();
                    let write = after.starts_with(" =") && !after.starts_with(" ==");
                    out.push(json!({
                        "range": range(doc, i, i + wlen),
                        "kind": if write { 3 } else { 2 },
                    }));
                    i += wlen;
                } else {
                    i += 1;
                }
            }
            Value::Array(out)
        }
        "textDocument/hover" => {
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let (start, end) = word_at(doc, at(doc, params));
            let word = doc.slice_to_string(start..end);
            match functions(docs).into_iter().find(|(n, _)| *n == word) {
                Some((name, params)) => json!({
                    "contents": { "kind": "markdown",
                                  "value": format!("```rust\nfn {name}({params})\n```\nDocs for **{name}**") },
                    "range": range(doc, start, end),
                }),
                None => Value::Null,
            }
        }
        "textDocument/signatureHelp" => {
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let caret = at(doc, params);
            let before: Vec<char> = doc.slice_to_string(0..caret).chars().collect();
            let (mut depth, mut commas, mut open_at) = (0i32, 0u32, None);
            for (i, c) in before.iter().enumerate().rev() {
                match c {
                    ')' => depth += 1,
                    '(' if depth == 0 => {
                        open_at = Some(i);
                        break;
                    }
                    '(' => depth -= 1,
                    ',' if depth == 0 => commas += 1,
                    _ => {}
                }
            }
            let Some(open_at) = open_at else {
                return Some(Value::Null);
            };
            let (start, _) = word_at(doc, open_at);
            let name = doc.slice_to_string(start..open_at);
            match functions(docs).into_iter().find(|(n, _)| *n == name) {
                Some((name, params)) => {
                    let label = format!("fn {name}({params})");
                    let mut offset = label.find('(').unwrap_or(0) + 1;
                    let parameters: Vec<Value> = params
                        .split(',')
                        .filter(|p| !p.trim().is_empty())
                        .map(|p| {
                            let lead = p.len() - p.trim_start().len();
                            let s = label[..offset + lead].encode_utf16().count();
                            let e = s + p.trim().encode_utf16().count();
                            offset += p.len() + 1;
                            json!({ "label": [s, e] })
                        })
                        .collect();
                    json!({ "signatures": [{ "label": label, "parameters": parameters,
                                              "documentation": format!("Docs for {name}") }],
                            "activeSignature": 0, "activeParameter": commas })
                }
                None => Value::Null,
            }
        }
        "workspace/symbol" => {
            let query = params["query"].as_str().unwrap_or_default().to_lowercase();
            let mut uris: Vec<&String> = docs.keys().collect();
            uris.sort();
            let mut out = Vec::new();
            for u in uris {
                let doc = &docs[u].doc;
                let text = doc.text();
                for (i, _) in text.match_indices("fn ") {
                    let name: String = text[i + 3..].chars().take_while(|c| is_word(*c)).collect();
                    if name.is_empty() || !name.to_lowercase().contains(&query) {
                        continue;
                    }
                    let start = doc.byte_to_char(i + 3);
                    out.push(json!({
                        "name": name, "kind": 12, "containerName": "fake",
                        "location": { "uri": u, "range": range(doc, start, start + name.chars().count()) },
                    }));
                }
            }
            if query == "dep" {
                out.push(json!({ "name": "dep_fn", "kind": 12,
                    "location": { "uri": "file:///nonexistent-dependency/src/lib.rs",
                                  "range": { "start": { "line": 3, "character": 4 },
                                             "end": { "line": 3, "character": 10 } } } }));
                out.push(
                    json!({ "name": "virtual", "kind": 5, "location": { "uri": "untitled:x" } }),
                );
            }
            Value::Array(out)
        }
        "textDocument/references" => {
            // A file this server has not opened (another project's) is
            // read from disk, as real servers do.
            let on_disk = match open {
                Some(_) => None,
                None => from_disk(uri),
            };
            let Some(doc) = open.map(|o| &o.doc).or(on_disk.as_ref()) else {
                return Some(Value::Null);
            };
            let (start, end) = word_at(doc, at(doc, params));
            let word = doc.slice_to_string(start..end);
            if word.is_empty() {
                return Some(json!([]));
            }
            let mut uris: Vec<&String> = docs.keys().collect();
            uris.sort();
            let mut out = Vec::new();
            for u in uris {
                for (s, e) in occurrences(&docs[u].doc, &word) {
                    out.push(json!({ "uri": u, "range": range(&docs[u].doc, s, e) }));
                }
            }
            // Real servers read the whole project: `closed.rs` beside the
            // file stands for what nobody opened.
            if let Some((folder, _)) = uri.rsplit_once('/') {
                let closed = format!("{folder}/closed.rs");
                if let Some(doc) = from_disk(&closed).filter(|_| !docs.contains_key(&closed)) {
                    for (s, e) in occurrences(&doc, &word) {
                        out.push(json!({ "uri": closed, "range": range(&doc, s, e) }));
                    }
                }
            }
            Value::Array(out)
        }
        "textDocument/formatting" | "textDocument/rangeFormatting" => {
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let mut edits = Vec::new();
            let lines = match params.get("range") {
                Some(r) => {
                    let line = |p: &Value| p["line"].as_u64().unwrap_or(0) as usize;
                    line(&r["start"])..line(&r["end"]) + 1
                }
                None => 0..doc.len_lines(),
            };
            // `TAB_SIZE` becomes the options it was asked with.
            if let Some(i) = doc.text().find("TAB_SIZE") {
                let c = doc.text()[..i].chars().count();
                let o = &params["options"];
                edits.push(json!({ "range": range(doc, c, c + 8),
                    "newText": format!("tab={} spaces={}", o["tabSize"], o["insertSpaces"]) }));
            }
            for line in lines.clone().filter(|l| *l < doc.len_lines()) {
                let text = doc.line(line).map(|l| l.to_string()).unwrap_or_default();
                let body = text.trim_end_matches(['\n', '\r']);
                let trimmed = body.trim_end_matches([' ', '\t']);
                if trimmed.len() < body.len() {
                    let base = doc.line_to_char(line);
                    let s = base + trimmed.chars().count();
                    let e = base + body.chars().count();
                    edits.push(json!({ "range": range(doc, s, e), "newText": "" }));
                }
            }
            if doc.text().contains("BAD_FORMAT") {
                edits.push(json!({ "range": range(doc, 0, 3), "newText": "a" }));
                edits.push(json!({ "range": range(doc, 1, 2), "newText": "b" }));
            }
            Value::Array(edits)
        }
        "textDocument/prepareRename" => {
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let (start, end) = word_at(doc, at(doc, params));
            if start == end {
                return Some(Value::Null);
            }
            json!({ "range": range(doc, start, end), "placeholder": doc.slice_to_string(start..end) })
        }
        "textDocument/rename" => {
            let Some(Open { doc, .. }) = open else {
                return Some(Value::Null);
            };
            let (start, end) = word_at(doc, at(doc, params));
            let word = doc.slice_to_string(start..end);
            let new_name = params["newName"].as_str().unwrap_or_default();
            // JDT LS after an edit it has not read: another name is renamed.
            let word = match new_name {
                "RENAMES_ANOTHER" => {
                    let (start, end) = word_at(doc, 0);
                    doc.slice_to_string(start..end)
                }
                _ => word,
            };
            let mut uris: Vec<&String> = docs.keys().collect();
            uris.sort();
            let changes: Vec<Value> = uris
                .into_iter()
                .filter_map(|u| {
                    let o = &docs[u];
                    let edits: Vec<Value> = occurrences(&o.doc, &word)
                        .into_iter()
                        .map(|(s, e)| json!({ "range": range(&o.doc, s, e), "newText": new_name }))
                        .collect();
                    (!edits.is_empty()).then(|| {
                        json!({ "textDocument": { "uri": u, "version": o.version }, "edits": edits })
                    })
                })
                .collect();
            json!({ "documentChanges": changes })
        }
        "textDocument/codeAction" => {
            let Some(Open { doc, .. }) = open else {
                return Some(json!([]));
            };
            if let Some(only) = params["context"]["only"].as_array() {
                return Some(scoped_actions(doc, uri, &params["range"], only));
            }
            let diagnostics = params["context"]["diagnostics"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let Some(diag) = diagnostics.iter().find(|d| d["message"] == "fake error") else {
                return Some(json!([]));
            };
            let edit =
                json!({ "changes": { uri: [ { "range": diag["range"], "newText": "OK" } ] } });
            let _ = doc;
            json!([
                { "title": "Replace ERROR with OK", "kind": "quickfix", "isPreferred": true,
                  "diagnostics": [diag], "edit": edit },
                { "title": "Replace ERROR with FIXED (resolved)", "kind": "quickfix",
                  "data": { "range": diag["range"], "uri": uri } },
                { "title": "Run server fix", "command": "fake.fix", "arguments": [] },
                { "title": "Unavailable fix", "kind": "quickfix",
                  "disabled": { "reason": "not applicable here" } },
            ])
        }
        "codeAction/resolveFixAll" => {
            let mut action = params.clone();
            let data = &params["data"];
            let target = data["uri"].as_str().unwrap_or_default();
            action["edit"] = json!({ "changes": { target: [
                { "range": data["range"], "newText": params["scope"] } ] } });
            action
        }
        "codeAction/resolve" => {
            let mut action = params.clone();
            let data = &params["data"];
            let target = data["uri"].as_str().unwrap_or_default();
            action["edit"] = json!({ "changes": { target: [ { "range": data["range"], "newText": "FIXED" } ] } });
            action
        }
        _ => return None,
    })
}

/// Code actions asked with `context.only`. The answer deliberately
/// includes kinds that were not asked for, as some servers do, so the
/// client's own filtering is tested.
fn scoped_actions(doc: &Document, uri: &str, range: &Value, only: &[Value]) -> Value {
    let asked = |k: &str| only.iter().any(|o| o == k);
    let text = doc.text();
    let edit = |r: Value, new_text: String| json!({ "changes": { uri: [ { "range": r, "newText": new_text } ] } });
    let mut out = Vec::new();
    if only
        .iter()
        .any(|o| o.as_str().is_some_and(|k| k.starts_with("refactor")))
    {
        out.push(
            json!({ "title": "Extract into variable", "kind": "refactor.extract.variable",
            "edit": edit(range.clone(), "extracted".into()) }),
        );
        out.push(
            json!({ "title": "Inline variable", "kind": "refactor.inline",
            "edit": edit(range.clone(), "inlined".into()) }),
        );
        out.push(json!({ "title": "Move to module", "kind": "refactor.move",
            "edit": edit(range.clone(), "moved".into()) }));
        out.push(json!({ "title": "A quick fix", "kind": "quickfix",
            "edit": edit(range.clone(), "fixed".into()) }));
        // Two menus only the server's own client opens; the second one
        // is not as a provider would expect it.
        let inner = |title: &str| {
            json!({ "title": title, "kind": "refactor.rewrite",
            "data": { "uri": uri, "range": range } })
        };
        for (title, inside) in [
            (
                "Convert number",
                json!([inner("Convert to hex"), inner("Convert to binary")]),
            ),
            ("Convert oddly", json!("later")),
        ] {
            out.push(json!({ "title": title, "kind": "refactor.rewrite",
                "command": { "title": title, "command": "fake.menu", "arguments": [inside] },
                "data": { "uri": uri, "range": range } }));
        }
        // Computed by a server command (allowlisted by a test provider)
        // and by one that is not.
        out.push(
            json!({ "title": "Extract into function", "kind": "refactor.extract.function",
            "command": { "title": "Extract into function", "command": "fake.refactor",
                "arguments": [uri, range, "function_call()"] } }),
        );
        out.push(
            json!({ "title": "Extract into class", "kind": "refactor.extract.class",
            "command": { "title": "Extract into class", "command": "fake.unlisted",
                "arguments": [uri] } }),
        );
    }
    // Imports: the leading `use` lines.
    let lines: Vec<&str> = text.lines().collect();
    let uses = lines.iter().take_while(|l| l.starts_with("use ")).count();
    let block =
        json!({ "start": { "line": 0, "character": 0 }, "end": { "line": uses, "character": 0 } });
    if asked("source.organizeImports") && uses > 0 {
        let mut sorted: Vec<&str> = lines[..uses].to_vec();
        sorted.sort();
        let new_text: String = sorted.iter().map(|l| format!("{l}\n")).collect();
        out.push(
            json!({ "title": "Organize imports", "kind": "source.organizeImports",
            "edit": edit(block.clone(), new_text) }),
        );
    }
    // Batch safe fixes (P4-016): in a document marked `SAFE_FIXES`, each
    // `ERROR` gets a preferred fix; the first also gets an overlapping
    // preferred fix, a preferred fix that also runs a command, and one
    // that is not preferred.
    if asked("quickfix") && text.contains("SAFE_FIXES") {
        for (n, (start, _)) in text.match_indices("ERROR").enumerate() {
            let s = doc.char_to_utf16(doc.byte_to_char(start));
            let e = doc.char_to_utf16(doc.byte_to_char(start) + 5);
            let r = json!({ "start": { "line": s.line, "character": s.character },
                "end": { "line": e.line, "character": e.character } });
            out.push(
                json!({ "title": format!("Replace ERROR {n} with OK"), "kind": "quickfix",
                "isPreferred": true, "edit": edit(r.clone(), "OK".into()) }),
            );
            if n == 0 {
                out.push(
                    json!({ "title": "Replace ERROR 0 with NO", "kind": "quickfix",
                    "isPreferred": true, "edit": edit(r.clone(), "NO".into()) }),
                );
                out.push(json!({ "title": "Fix with a command", "kind": "quickfix",
                    "isPreferred": true, "edit": edit(r.clone(), "CMD".into()),
                    "command": { "title": "x", "command": "fake.fix", "arguments": [] } }));
                out.push(json!({ "title": "Not preferred", "kind": "quickfix",
                    "edit": edit(r, "MAYBE".into()) }));
            }
        }
    }
    if asked("quickfix") && uses > 0 {
        let kept: String = lines[..uses]
            .iter()
            .filter(|l| !l.contains("unused"))
            .map(|l| format!("{l}\n"))
            .collect();
        out.push(
            json!({ "title": "Remove all unused imports", "kind": "quickfix",
            "edit": edit(block, kept) }),
        );
        out.push(
            json!({ "title": "Add a missing semicolon", "kind": "quickfix",
            "edit": edit(range.clone(), ";".into()) }),
        );
    }
    Value::Array(out)
}

/// Whole-word occurrences of `word`, as char ranges.
fn occurrences(doc: &Document, word: &str) -> Vec<(usize, usize)> {
    let text: Vec<char> = doc.text().chars().collect();
    let needle: Vec<char> = word.chars().collect();
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    let mut i = 0;
    while i + needle.len() <= text.len() {
        if text[i..i + needle.len()] == needle[..]
            && (i == 0 || !is_word(text[i - 1]))
            && text.get(i + needle.len()).is_none_or(|c| !is_word(*c))
        {
            out.push((i, i + needle.len()));
            i += needle.len();
        } else {
            i += 1;
        }
    }
    out
}
