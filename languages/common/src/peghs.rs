//! Safe Rust wrapper around `libpeghs` (`peghs.h`, ADR 0113 / root ADR 0023)
//! using `mimoid::json` with zero external Rust crate dependencies.

use mimoid::json::{JsonValue, parse_json};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::ptr;

const PEGHS_JSON: c_int = 0;

#[repr(C)]
struct PeghsGrammarRaw {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn peghs_grammar_load(
        request: *const u8,
        len: usize,
        grammar: *mut *mut PeghsGrammarRaw,
        diagnostics: *mut *mut u8,
        diagnostics_len: *mut usize,
    ) -> c_int;
    fn peghs_grammar_free(grammar: *mut PeghsGrammarRaw);
    fn peghs_parse(
        grammar: *const PeghsGrammarRaw,
        input: *const u8,
        len: usize,
        format: c_int,
        out: *mut *mut u8,
        out_len: *mut usize,
    ) -> c_int;
    fn peghs_free(bytes: *mut u8);
    fn peghs_version() -> *const c_char;
}

/// Source position in a `libpeghs` CST node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pos {
    pub offset: usize,
    pub line: usize,
    pub column: usize,
}

/// Byte/char range of a CST node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub start: Pos,
    pub end: Pos,
}

/// Node in the Concrete Syntax Tree emitted by `peghs_parse(..., PEGHS_JSON, ...)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CstNode {
    pub is_token: bool,
    pub kind: String,
    pub label: Option<String>,
    pub text: String,
    pub span: Span,
    pub children: Vec<CstNode>,
}

/// Result of parsing input with a loaded `.hpeg` grammar.
#[derive(Debug, Clone)]
pub struct CstOutput {
    pub cst: CstNode,
    pub errors: Vec<String>,
}

/// Compiled `libpeghs` grammar handle. Thread-safe for concurrent `parse` calls.
pub struct PeghsGrammar {
    raw: *mut PeghsGrammarRaw,
}

unsafe impl Send for PeghsGrammar {}
unsafe impl Sync for PeghsGrammar {}

impl Drop for PeghsGrammar {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { peghs_grammar_free(self.raw) };
            self.raw = ptr::null_mut();
        }
    }
}

/// Return the version string reported by `libpeghs`.
#[must_use]
pub fn libpeghs_version() -> String {
    let p = unsafe { peghs_version() };
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl PeghsGrammar {
    /// Compile an `.hpeg` grammar source string into an in-process `libpeghs` grammar.
    pub fn load(grammar_src: &str, entry: Option<&str>) -> Result<Self, String> {
        let entry_json = match entry {
            Some(e) => json_escape(e),
            None => "null".to_owned(),
        };
        let request = format!(
            "{{\"grammar\":{},\"entry\":{},\"imports\":{{}}}}",
            json_escape(grammar_src),
            entry_json
        );
        let mut raw: *mut PeghsGrammarRaw = ptr::null_mut();
        let mut diag_ptr: *mut u8 = ptr::null_mut();
        let mut diag_len: usize = 0;

        let rc = unsafe {
            peghs_grammar_load(
                request.as_ptr(),
                request.len(),
                &mut raw,
                &mut diag_ptr,
                &mut diag_len,
            )
        };

        let diag = if !diag_ptr.is_null() {
            let bytes = unsafe { std::slice::from_raw_parts(diag_ptr, diag_len) };
            let s = String::from_utf8_lossy(bytes).into_owned();
            unsafe { peghs_free(diag_ptr) };
            s
        } else {
            String::new()
        };

        if rc != 0 || raw.is_null() {
            if !raw.is_null() {
                unsafe { peghs_grammar_free(raw) };
            }
            return Err(format!("peghs_grammar_load failed (rc={rc}): {diag}"));
        }
        Ok(Self { raw })
    }

    /// Parse raw UTF-8 (or check non-UTF-8 rejection) bytes into raw JSON string and exit code.
    pub fn parse_raw_json_bytes(&self, input: &[u8]) -> Result<(i32, String), String> {
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;
        let rc = unsafe {
            peghs_parse(
                self.raw,
                input.as_ptr(),
                input.len(),
                PEGHS_JSON,
                &mut out_ptr,
                &mut out_len,
            )
        };
        if rc < 0 || out_ptr.is_null() {
            return Err(format!("peghs_parse internal error (rc={rc})"));
        }
        let bytes = unsafe { std::slice::from_raw_parts(out_ptr, out_len) };
        let json_str = String::from_utf8_lossy(bytes).into_owned();
        unsafe { peghs_free(out_ptr) };
        Ok((rc, json_str))
    }

    /// Parse source code with `trivia` token kinds stripped recursively from child lists.
    pub fn parse_cst(&self, input: &str, trivia_kinds: &[&str]) -> Result<CstOutput, String> {
        let (rc, json_str) = self.parse_raw_json_bytes(input.as_bytes())?;
        if rc == 2 {
            return Err(format!("libpeghs UTF-8 error: {json_str}"));
        }
        let val = parse_json(&json_str).map_err(|e| format!("CST JSON decode error: {e}"))?;
        let errors = val
            .get("errors")
            .and_then(JsonValue::as_array)
            .map(|arr| arr.iter().map(|e| format!("{e:?}")).collect::<Vec<_>>())
            .unwrap_or_default();
        if rc != 0 || !errors.is_empty() {
            return Err(format!(
                "syntax error (rc={rc}): {}",
                val.get("errors")
                    .map(format_json_compact)
                    .unwrap_or_else(|| json_str.clone())
            ));
        }
        let cst_v = val
            .get("cst")
            .ok_or_else(|| "missing 'cst' field in libpeghs JSON output".to_owned())?;
        let cst = decode_cst_node(cst_v, trivia_kinds)?;
        Ok(CstOutput { cst, errors })
    }
}

fn json_usize(v: Option<&JsonValue>) -> usize {
    match v {
        Some(JsonValue::Num(s)) => s.parse::<usize>().unwrap_or(0),
        _ => 0,
    }
}

fn decode_pos(v: Option<&JsonValue>) -> Pos {
    Pos {
        offset: json_usize(v.and_then(|o| o.get("offset"))),
        line: json_usize(v.and_then(|o| o.get("line"))),
        column: json_usize(v.and_then(|o| o.get("column"))),
    }
}

fn decode_cst_node(v: &JsonValue, trivia_kinds: &[&str]) -> Result<CstNode, String> {
    let ty = v
        .get("type")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| "CST node missing 'type'".to_owned())?;
    let kind = v
        .get("kind")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .to_owned();
    let label = v
        .get("label")
        .and_then(JsonValue::as_str)
        .map(str::to_owned);
    let range = v.get("range");
    let span = Span {
        start: decode_pos(range.and_then(|r| r.get("start"))),
        end: decode_pos(range.and_then(|r| r.get("end"))),
    };
    let is_token = ty == "token";
    let text = v
        .get("text")
        .and_then(JsonValue::as_str)
        .unwrap_or("")
        .to_owned();
    let mut children = Vec::new();
    if let Some(arr) = v.get("children").and_then(JsonValue::as_array) {
        for ch in arr {
            let child = decode_cst_node(ch, trivia_kinds)?;
            if child.is_token && trivia_kinds.contains(&child.kind.as_str()) {
                continue;
            }
            if !child.is_token
                && child.children.is_empty()
                && child.text.is_empty()
                && trivia_kinds.contains(&child.kind.as_str())
            {
                continue;
            }
            children.push(child);
        }
    }
    Ok(CstNode {
        is_token,
        kind,
        label,
        text,
        span,
        children,
    })
}

fn format_json_compact(v: &JsonValue) -> String {
    match v {
        JsonValue::Null => "null".to_owned(),
        JsonValue::Bool(b) => b.to_string(),
        JsonValue::Num(s) => s.clone(),
        JsonValue::Str(s) => json_escape(s),
        JsonValue::Array(xs) => format!(
            "[{}]",
            xs.iter()
                .map(format_json_compact)
                .collect::<Vec<_>>()
                .join(",")
        ),
        JsonValue::Object(fs) => format!(
            "{{{}}}",
            fs.iter()
                .map(|(k, val)| format!("{}:{}", json_escape(k), format_json_compact(val)))
                .collect::<Vec<_>>()
                .join(",")
        ),
    }
}

/// Error message for a declaration that a frontend cannot lower (ADR 0051):
/// `<line>:<column>: unsupported declaration `<kind>``, from `node.span.start` (1-based).
/// The CLI prefixes it with `<file>: `.
#[must_use]
pub fn unsupported_declaration(node: &CstNode) -> String {
    format!(
        "{}:{}: unsupported declaration `{}`",
        node.span.start.line, node.span.start.column, node.kind
    )
}

/// Error message for a reference that resolves nowhere (ADR 0052):
/// `<line>:<column>: unresolved name `<name>``, where `<name>` is the node's token text.
/// The CLI prefixes it with `<file>:`.
#[must_use]
pub fn unresolved_name(node: &CstNode) -> String {
    format!(
        "{}:{}: unresolved name `{}`",
        node.span.start.line,
        node.span.start.column,
        node.collect_text().trim()
    )
}

/// Error message for an `import` or `open` of a module that is not among the inputs
/// (ADR 0052): `<line>:<column>: unknown module `<name>``, at the declaration `node`.
#[must_use]
pub fn unknown_module(node: &CstNode, name: &str) -> String {
    format!(
        "{}:{}: unknown module `{name}`",
        node.span.start.line, node.span.start.column
    )
}

impl CstNode {
    /// Collect concatenated non-trivia token text inside this subtree.
    #[must_use]
    pub fn collect_text(&self) -> String {
        let mut out = String::new();
        self.push_text(&mut out);
        out
    }

    fn push_text(&self, out: &mut String) {
        if self.is_token {
            out.push_str(&self.text);
        } else {
            for ch in &self.children {
                ch.push_text(out);
            }
        }
    }

    /// Collect space-separated token texts (useful for diagnostics or operator inspection).
    #[must_use]
    pub fn collect_tokens(&self) -> Vec<(&str, &str)> {
        let mut out = Vec::new();
        self.push_tokens(&mut out);
        out
    }

    fn push_tokens<'a>(&'a self, out: &mut Vec<(&'a str, &'a str)>) {
        if self.is_token {
            out.push((&self.kind, &self.text));
        } else {
            for ch in &self.children {
                ch.push_tokens(out);
            }
        }
    }

    /// Extract exact slice from the original source using CST offsets (when available).
    #[must_use]
    pub fn slice<'a>(&self, src: &'a str) -> &'a str {
        let s = self.span.start.offset.min(src.len());
        let e = self.span.end.offset.min(src.len());
        if s <= e && src.is_char_boundary(s) && src.is_char_boundary(e) {
            &src[s..e]
        } else {
            ""
        }
    }

    /// First direct child rule with `kind`.
    #[must_use]
    pub fn child_rule(&self, kind: &str) -> Option<&CstNode> {
        self.children.iter().find(|c| !c.is_token && c.kind == kind)
    }

    /// All direct child rules with `kind`.
    #[must_use]
    pub fn child_rules(&self, kind: &str) -> Vec<&CstNode> {
        self.children
            .iter()
            .filter(|c| !c.is_token && c.kind == kind)
            .collect()
    }

    /// Find the first descendant (depth-first) rule matching `kind`.
    #[must_use]
    pub fn find_first(&self, kind: &str) -> Option<&CstNode> {
        if !self.is_token && self.kind == kind {
            return Some(self);
        }
        for c in &self.children {
            if let Some(found) = c.find_first(kind) {
                return Some(found);
            }
        }
        None
    }

    /// Collect all descendants (depth-first) matching rule `kind`.
    #[must_use]
    pub fn find_all(&self, kind: &str) -> Vec<&CstNode> {
        let mut out = Vec::new();
        self.push_all(kind, &mut out);
        out
    }

    fn push_all<'a>(&'a self, kind: &str, out: &mut Vec<&'a CstNode>) {
        if !self.is_token && self.kind == kind {
            out.push(self);
            return;
        }
        for c in &self.children {
            c.push_all(kind, out);
        }
    }

    /// Check if any direct child token equals `text`.
    #[must_use]
    pub fn has_token(&self, text: &str) -> bool {
        self.children.iter().any(|c| c.is_token && c.text == text)
    }

    /// Dump compact S-expr style representation for debugging CST structure.
    #[must_use]
    pub fn debug_tree(&self, max_depth: usize) -> String {
        let mut out = String::new();
        self.fmt_debug(0, max_depth, &mut out);
        out
    }

    fn fmt_debug(&self, depth: usize, max_depth: usize, out: &mut String) {
        use std::fmt::Write;
        if depth > max_depth {
            return;
        }
        let indent = "  ".repeat(depth);
        if self.is_token {
            let _ = writeln!(out, "{indent}TOK({}) {:?}", self.kind, self.text);
        } else {
            let _ = writeln!(
                out,
                "{indent}RULE({}) [{}:{}-{}:{}]",
                self.kind,
                self.span.start.line,
                self.span.start.column,
                self.span.end.line,
                self.span.end.column
            );
            for ch in &self.children {
                ch.fmt_debug(depth + 1, max_depth, out);
            }
        }
    }
}
