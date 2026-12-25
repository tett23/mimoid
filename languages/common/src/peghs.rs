//! Safe Rust wrapper around `libpeghs` (`peghs.h`, ADR 0113 / root ADR 0023)
//! using `mimoid::json` with zero external Rust crate dependencies.

use mimoid::json::{JsonValue, parse_json};
#[cfg(feature = "peghs")]
use std::ffi::CStr;
#[cfg(feature = "peghs")]
use std::os::raw::{c_char, c_int};
#[cfg(feature = "peghs")]
use std::ptr;

#[cfg(feature = "peghs")]
const PEGHS_JSON: c_int = 0;
#[cfg(feature = "peghs")]
const PEGHS_JSON_CST: c_int = 2;
#[cfg(feature = "peghs")]
const PEGHS_CBOR_CST: c_int = 3;

#[cfg(feature = "peghs")]
#[repr(C)]
struct PeghsGrammarRaw {
    _private: [u8; 0],
}

#[cfg(feature = "peghs")]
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
#[cfg(feature = "peghs")]
pub struct PeghsGrammar {
    raw: *mut PeghsGrammarRaw,
}

#[cfg(feature = "peghs")]
unsafe impl Send for PeghsGrammar {}
#[cfg(feature = "peghs")]
unsafe impl Sync for PeghsGrammar {}

#[cfg(feature = "peghs")]
impl Drop for PeghsGrammar {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe { peghs_grammar_free(self.raw) };
            self.raw = ptr::null_mut();
        }
    }
}

/// Return the version string reported by `libpeghs`.
#[cfg(feature = "peghs")]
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

#[cfg(feature = "peghs")]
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
        self.parse_with_format(input, PEGHS_JSON)
    }

    /// Parse raw UTF-8 (or check non-UTF-8 rejection) bytes into raw CBOR CST bytes and exit code.
    pub fn parse_raw_cbor_cst_bytes(&self, input: &[u8]) -> Result<(i32, Vec<u8>), String> {
        self.parse_with_format_bytes(input, PEGHS_CBOR_CST)
    }

    fn parse_with_format(&self, input: &[u8], format: c_int) -> Result<(i32, String), String> {
        let (rc, bytes) = self.parse_with_format_bytes(input, format)?;
        Ok((rc, String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn parse_with_format_bytes(
        &self,
        input: &[u8],
        format: c_int,
    ) -> Result<(i32, Vec<u8>), String> {
        let mut out_ptr: *mut u8 = ptr::null_mut();
        let mut out_len: usize = 0;
        let rc = unsafe {
            peghs_parse(
                self.raw,
                input.as_ptr(),
                input.len(),
                format,
                &mut out_ptr,
                &mut out_len,
            )
        };
        if rc < 0 || out_ptr.is_null() {
            return Err(format!("peghs_parse internal error (rc={rc})"));
        }
        let bytes = unsafe { std::slice::from_raw_parts(out_ptr, out_len) }.to_vec();
        unsafe { peghs_free(out_ptr) };
        Ok((rc, bytes))
    }

    /// Parse source code with `trivia` token kinds stripped recursively from child lists.
    /// The CST JSON is read by [`read_cst_json`], which has no nesting limit (ADR 0059).
    /// Uses `PEGHS_JSON_CST` so `libpeghs` skips AST parsing (ADR 0086).
    pub fn parse_cst(&self, input: &str, trivia_kinds: &[&str]) -> Result<CstOutput, String> {
        let (rc, json_str) = self.parse_with_format(input.as_bytes(), PEGHS_JSON_CST)?;
        if rc == 2 {
            return Err(format!("libpeghs UTF-8 error: {json_str}"));
        }
        let CstJson { cst, errors } = read_cst_json(&json_str, trivia_kinds)
            .map_err(|e| format!("CST JSON decode error: {e}"))?;
        if rc != 0 || !errors.is_empty() {
            return Err(format!(
                "syntax error (rc={rc}): {}",
                format_json_compact(&JsonValue::Array(errors))
            ));
        }
        let cst = cst.ok_or_else(|| "missing 'cst' field in libpeghs JSON output".to_owned())?;
        Ok(CstOutput {
            cst,
            errors: Vec::new(),
        })
    }
}

/// The parts of a `libpeghs` CST JSON document (ADR 0059).
#[derive(Debug)]
pub struct CstJson {
    /// The tree, with trivia removed; `None` for `"cst": null` or a missing `cst`.
    pub cst: Option<CstNode>,
    /// The `errors` array, read by the ADR 0026 reader.
    pub errors: Vec<JsonValue>,
}

/// Read the JSON that `peghs_parse` returns (ADR 0059): a top-level object with `cst`,
/// `ast` and `errors`, whose nodes have `type`, `kind`, `label`, `range`, `text` and
/// `children`. Nodes are read with an explicit stack, so the nesting depth has no limit.
/// JSON of any other shape is an error. Child tokens of a `trivia_kinds` kind, and empty
/// child rules of such a kind, are dropped.
pub fn read_cst_json(json: &str, trivia_kinds: &[&str]) -> Result<CstJson, String> {
    let mut sc = Scanner { s: json, i: 0 };
    let mut cst = None;
    let mut errors = Vec::new();
    sc.ws();
    sc.object_fields(|sc, key| {
        match key {
            "cst" => {
                cst = if sc.eat_literal("null") {
                    None
                } else {
                    Some(read_cst_node(sc, trivia_kinds)?)
                };
            }
            "ast" => sc.skip_value()?,
            "errors" => {
                let start = sc.i;
                sc.skip_value()?;
                errors = match parse_json(&sc.s[start..sc.i]).map_err(|e| e.to_string())? {
                    JsonValue::Array(xs) => xs,
                    _ => return Err("'errors' is not an array".to_owned()),
                };
            }
            other => return Err(format!("unexpected key '{other}' at byte {}", sc.i)),
        }
        Ok(())
    })?;
    sc.ws();
    if sc.i != json.len() {
        return Err(format!("trailing characters at byte {}", sc.i));
    }
    Ok(CstJson { cst, errors })
}

/// Decode a `peg-hs` CBOR CST document (`{"cst": ..., "ast": ..., "errors": [...]}`)
/// without recursion (ADR 0059, ADR 0119). Child tokens of a `trivia_kinds` kind, and
/// empty child rules of such a kind, are dropped.
pub fn read_cst_cbor(cbor: &[u8], trivia_kinds: &[&str]) -> Result<CstJson, String> {
    let mut sc = CborScanner { b: cbor, i: 0 };
    let mut cst = None;
    let mut errors = Vec::new();
    sc.map_fields(|sc, key| {
        match key {
            "cst" => {
                cst = if sc.eat_null() {
                    None
                } else {
                    Some(read_cbor_cst_node(sc, trivia_kinds)?)
                };
            }
            "ast" => sc.skip_value()?,
            "errors" => match sc.read_json_value()? {
                JsonValue::Array(xs) => errors = xs,
                other => {
                    drop_json_iteratively(other);
                    return Err("'errors' is not an array".to_owned());
                }
            },
            other => return Err(format!("unexpected key '{other}' at byte {}", sc.i)),
        }
        Ok(())
    })?;
    if sc.i != cbor.len() {
        return Err(format!("trailing bytes at byte {}", sc.i));
    }
    Ok(CstJson { cst, errors })
}

/// Decode a `peg-hs` CBOR CST payload into a [`CstNode`] with trivia stripped (ADR 0119).
/// Rejects syntax errors (`errors` non-empty) and missing/`null` `cst` trees.
pub fn decode_cbor_cst(cbor: &[u8], trivia_kinds: &[&str]) -> Result<CstNode, String> {
    let CstJson { cst, errors } =
        read_cst_cbor(cbor, trivia_kinds).map_err(|e| format!("CST CBOR decode error: {e}"))?;
    if !errors.is_empty() {
        return Err(format!(
            "syntax error: {}",
            format_json_compact(&JsonValue::Array(errors))
        ));
    }
    cst.ok_or_else(|| "missing 'cst' field in CBOR CST output".to_owned())
}

struct CborNodeFrame {
    builder: NodeBuilder,
    remaining_fields: usize,
    remaining_children: usize,
}

fn read_cbor_cst_node(sc: &mut CborScanner<'_>, trivia_kinds: &[&str]) -> Result<CstNode, String> {
    let mut parents: Vec<CborNodeFrame> = Vec::new();
    let mut remaining_fields = sc.map_len()?;
    let mut cur = NodeBuilder::default();
    loop {
        while remaining_fields == 0 {
            let node = cur.finish()?;
            let Some(mut parent) = parents.pop() else {
                return Ok(node);
            };
            parent.builder.push_child(node, trivia_kinds);
            parent.remaining_children -= 1;
            if parent.remaining_children > 0 {
                parents.push(parent);
                remaining_fields = sc.map_len()?;
                cur = NodeBuilder::default();
            } else {
                cur = parent.builder;
                remaining_fields = parent.remaining_fields;
            }
        }

        remaining_fields -= 1;
        let key = sc.string()?;
        match key.as_str() {
            "type" => cur.ty = Some(sc.string()?),
            "kind" => cur.kind = sc.opt_string()?.unwrap_or_default(),
            "label" => cur.label = sc.opt_string()?,
            "text" => cur.text = sc.opt_string()?.unwrap_or_default(),
            "range" => cur.span = read_cbor_range(sc)?,
            "children" => {
                let child_count = sc.array_len()?;
                if child_count > 0 {
                    parents.push(CborNodeFrame {
                        builder: std::mem::take(&mut cur),
                        remaining_fields,
                        remaining_children: child_count,
                    });
                    remaining_fields = sc.map_len()?;
                }
            }
            other => {
                return Err(format!(
                    "unexpected CST node key '{other}' at byte {}",
                    sc.i
                ));
            }
        }
    }
}

fn read_cbor_range(sc: &mut CborScanner<'_>) -> Result<Span, String> {
    let mut span = Span::default();
    sc.map_fields(|sc, key| {
        match key {
            "start" => span.start = read_cbor_pos(sc)?,
            "end" => span.end = read_cbor_pos(sc)?,
            other => return Err(format!("unexpected range key '{other}'")),
        }
        Ok(())
    })?;
    Ok(span)
}

fn read_cbor_pos(sc: &mut CborScanner<'_>) -> Result<Pos, String> {
    let mut pos = Pos::default();
    sc.map_fields(|sc, key| {
        let n = sc.usize_int()?;
        match key {
            "offset" => pos.offset = n,
            "line" => pos.line = n,
            "column" => pos.column = n,
            other => return Err(format!("unexpected position key '{other}'")),
        }
        Ok(())
    })?;
    Ok(pos)
}

enum CborJsonFrame {
    Array {
        items: Vec<JsonValue>,
        remaining: usize,
    },
    Object {
        fields: Vec<(String, JsonValue)>,
        key: Option<String>,
        remaining: usize,
    },
}

fn drop_json_iteratively(value: JsonValue) {
    let mut stack = vec![value];
    while let Some(v) = stack.pop() {
        match v {
            JsonValue::Array(xs) => stack.extend(xs),
            JsonValue::Object(fs) => {
                for (_, val) in fs {
                    stack.push(val);
                }
            }
            _ => {}
        }
    }
}

struct CborScanner<'a> {
    b: &'a [u8],
    i: usize,
}

impl CborScanner<'_> {
    fn remaining(&self) -> usize {
        self.b.len() - self.i
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn byte(&mut self) -> Result<u8, String> {
        let b = self
            .peek()
            .ok_or_else(|| format!("unexpected end of CBOR input at byte {}", self.i))?;
        self.i += 1;
        Ok(b)
    }

    fn skip_exact(&mut self, n: usize) -> Result<(), String> {
        if n > self.remaining() {
            return Err(format!("unexpected end of CBOR input at byte {}", self.i));
        }
        self.i += n;
        Ok(())
    }

    fn eat_null(&mut self) -> bool {
        if self.peek() == Some(0xf6) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn uint_arg(&mut self, info: u8) -> Result<u64, String> {
        match info {
            0..=23 => Ok(u64::from(info)),
            24 => Ok(u64::from(self.byte()?)),
            25 => {
                if self.remaining() < 2 {
                    return Err(format!("unexpected end of CBOR input at byte {}", self.i));
                }
                let val = u16::from_be_bytes([self.b[self.i], self.b[self.i + 1]]);
                self.i += 2;
                Ok(u64::from(val))
            }
            26 => {
                if self.remaining() < 4 {
                    return Err(format!("unexpected end of CBOR input at byte {}", self.i));
                }
                let val = u32::from_be_bytes([
                    self.b[self.i],
                    self.b[self.i + 1],
                    self.b[self.i + 2],
                    self.b[self.i + 3],
                ]);
                self.i += 4;
                Ok(u64::from(val))
            }
            27 => {
                if self.remaining() < 8 {
                    return Err(format!("unexpected end of CBOR input at byte {}", self.i));
                }
                let val = u64::from_be_bytes([
                    self.b[self.i],
                    self.b[self.i + 1],
                    self.b[self.i + 2],
                    self.b[self.i + 3],
                    self.b[self.i + 4],
                    self.b[self.i + 5],
                    self.b[self.i + 6],
                    self.b[self.i + 7],
                ]);
                self.i += 8;
                Ok(val)
            }
            _ => Err(format!(
                "unsupported CBOR additional info {info} at byte {}",
                self.i - 1
            )),
        }
    }

    fn map_len(&mut self) -> Result<usize, String> {
        let start = self.i;
        let head = self.byte()?;
        if head >> 5 != 5 {
            return Err(format!("expected CBOR map at byte {start}"));
        }
        let len = usize::try_from(self.uint_arg(head & 0x1f)?)
            .map_err(|_| format!("CBOR map length overflow at byte {start}"))?;
        if len.saturating_mul(2) > self.remaining() {
            return Err(format!("unexpected end of CBOR input at byte {}", self.i));
        }
        Ok(len)
    }

    fn array_len(&mut self) -> Result<usize, String> {
        let start = self.i;
        let head = self.byte()?;
        if head >> 5 != 4 {
            return Err(format!("expected CBOR array at byte {start}"));
        }
        let len = usize::try_from(self.uint_arg(head & 0x1f)?)
            .map_err(|_| format!("CBOR array length overflow at byte {start}"))?;
        if len > self.remaining() {
            return Err(format!("unexpected end of CBOR input at byte {}", self.i));
        }
        Ok(len)
    }

    fn map_fields(
        &mut self,
        mut field: impl FnMut(&mut Self, &str) -> Result<(), String>,
    ) -> Result<(), String> {
        let len = self.map_len()?;
        for _ in 0..len {
            let key = self.string()?;
            field(self, &key)?;
        }
        Ok(())
    }

    fn usize_int(&mut self) -> Result<usize, String> {
        let start = self.i;
        let head = self.byte()?;
        if head >> 5 != 0 {
            return Err(format!(
                "expected non-negative CBOR integer at byte {start}"
            ));
        }
        let v = self.uint_arg(head & 0x1f)?;
        usize::try_from(v).map_err(|_| format!("integer overflow at byte {start}"))
    }

    fn string(&mut self) -> Result<String, String> {
        let start = self.i;
        let head = self.byte()?;
        if head >> 5 != 3 {
            return Err(format!("expected CBOR text string at byte {start}"));
        }
        let len = usize::try_from(self.uint_arg(head & 0x1f)?)
            .map_err(|_| format!("CBOR string length overflow at byte {start}"))?;
        if len > self.remaining() {
            return Err(format!("unexpected end of CBOR input at byte {}", self.i));
        }
        let body_start = self.i;
        let slice = &self.b[body_start..body_start + len];
        self.i += len;
        std::str::from_utf8(slice)
            .map(ToOwned::to_owned)
            .map_err(|_| format!("invalid UTF-8 in CBOR text at byte {body_start}"))
    }

    fn opt_string(&mut self) -> Result<Option<String>, String> {
        if self.eat_null() {
            Ok(None)
        } else {
            self.string().map(Some)
        }
    }

    fn skip_value(&mut self) -> Result<(), String> {
        let mut remaining: Vec<usize> = vec![1];
        while let Some(top) = remaining.last_mut() {
            if *top == 0 {
                remaining.pop();
                continue;
            }
            *top -= 1;
            let start = self.i;
            let head = self.byte()?;
            let major = head >> 5;
            let info = head & 0x1f;
            match major {
                0 | 1 => {
                    self.uint_arg(info)?;
                }
                2 | 3 => {
                    let len = usize::try_from(self.uint_arg(info)?)
                        .map_err(|_| format!("CBOR length overflow at byte {start}"))?;
                    self.skip_exact(len)?;
                }
                4 => {
                    let len = usize::try_from(self.uint_arg(info)?)
                        .map_err(|_| format!("CBOR length overflow at byte {start}"))?;
                    if len > self.remaining() {
                        return Err(format!("unexpected end of CBOR input at byte {}", self.i));
                    }
                    if len > 0 {
                        remaining.push(len);
                    }
                }
                5 => {
                    let len = usize::try_from(self.uint_arg(info)?)
                        .map_err(|_| format!("CBOR length overflow at byte {start}"))?;
                    if len.saturating_mul(2) > self.remaining() {
                        return Err(format!("unexpected end of CBOR input at byte {}", self.i));
                    }
                    if len > 0 {
                        remaining.push(len * 2);
                    }
                }
                6 => {
                    self.uint_arg(info)?;
                    remaining.push(1);
                }
                7 => match info {
                    20..=22 => {}
                    24 => {
                        self.byte()?;
                    }
                    25 => self.skip_exact(2)?,
                    26 => self.skip_exact(4)?,
                    27 => self.skip_exact(8)?,
                    _ => {
                        return Err(format!(
                            "unsupported CBOR simple value (0x{head:02x}) at byte {start}"
                        ));
                    }
                },
                _ => unreachable!(),
            }
        }
        Ok(())
    }

    fn read_json_value(&mut self) -> Result<JsonValue, String> {
        let mut stack: Vec<CborJsonFrame> = Vec::new();
        loop {
            let start = self.i;
            let head = self.byte()?;
            let major = head >> 5;
            let info = head & 0x1f;
            let mut val = match major {
                0 => JsonValue::Num(self.uint_arg(info)?.to_string()),
                1 => {
                    let mag = i128::from(self.uint_arg(info)?);
                    JsonValue::Num((-1 - mag).to_string())
                }
                3 => {
                    let len = usize::try_from(self.uint_arg(info)?)
                        .map_err(|_| format!("CBOR string length overflow at byte {start}"))?;
                    if len > self.remaining() {
                        return Err(format!("unexpected end of CBOR input at byte {}", self.i));
                    }
                    let body_start = self.i;
                    let slice = &self.b[body_start..body_start + len];
                    self.i += len;
                    let s = std::str::from_utf8(slice)
                        .map(ToOwned::to_owned)
                        .map_err(|_| format!("invalid UTF-8 in CBOR text at byte {body_start}"))?;
                    JsonValue::Str(s)
                }
                4 => {
                    let len = usize::try_from(self.uint_arg(info)?)
                        .map_err(|_| format!("CBOR array length overflow at byte {start}"))?;
                    if len > self.remaining() {
                        return Err(format!("unexpected end of CBOR input at byte {}", self.i));
                    }
                    if len > 0 {
                        stack.push(CborJsonFrame::Array {
                            items: Vec::with_capacity(len),
                            remaining: len,
                        });
                        continue;
                    }
                    JsonValue::Array(Vec::new())
                }
                5 => {
                    let len = usize::try_from(self.uint_arg(info)?)
                        .map_err(|_| format!("CBOR map length overflow at byte {start}"))?;
                    if len.saturating_mul(2) > self.remaining() {
                        return Err(format!("unexpected end of CBOR input at byte {}", self.i));
                    }
                    if len > 0 {
                        let first_key = self.string()?;
                        stack.push(CborJsonFrame::Object {
                            fields: Vec::with_capacity(len),
                            key: Some(first_key),
                            remaining: len,
                        });
                        continue;
                    }
                    JsonValue::Object(Vec::new())
                }
                7 if head == 0xf4 => JsonValue::Bool(false),
                7 if head == 0xf5 => JsonValue::Bool(true),
                7 if head == 0xf6 => JsonValue::Null,
                _ => {
                    return Err(format!(
                        "unsupported CBOR item (0x{head:02x}) at byte {start}"
                    ));
                }
            };

            loop {
                match stack.last_mut() {
                    None => return Ok(val),
                    Some(CborJsonFrame::Array { items, remaining }) => {
                        items.push(val);
                        *remaining -= 1;
                        if *remaining == 0 {
                            let Some(CborJsonFrame::Array { items, .. }) = stack.pop() else {
                                unreachable!();
                            };
                            val = JsonValue::Array(items);
                        } else {
                            break;
                        }
                    }
                    Some(CborJsonFrame::Object {
                        fields,
                        key,
                        remaining,
                    }) => {
                        let k = key.take().unwrap();
                        fields.push((k, val));
                        *remaining -= 1;
                        if *remaining == 0 {
                            let Some(CborJsonFrame::Object { fields, .. }) = stack.pop() else {
                                unreachable!();
                            };
                            val = JsonValue::Object(fields);
                        } else {
                            *key = Some(self.string()?);
                            break;
                        }
                    }
                }
            }
        }
    }
}

/// A CST node whose object is still being read.
#[derive(Default)]
struct NodeBuilder {
    ty: Option<String>,
    kind: String,
    label: Option<String>,
    text: String,
    span: Span,
    children: Vec<CstNode>,
}

impl NodeBuilder {
    fn finish(self) -> Result<CstNode, String> {
        let ty = self
            .ty
            .ok_or_else(|| "CST node missing 'type'".to_owned())?;
        Ok(CstNode {
            is_token: ty == "token",
            kind: self.kind,
            label: self.label,
            text: self.text,
            span: self.span,
            children: self.children,
        })
    }

    fn push_child(&mut self, child: CstNode, trivia_kinds: &[&str]) {
        let trivia = trivia_kinds.contains(&child.kind.as_str());
        if trivia && (child.is_token || (child.children.is_empty() && child.text.is_empty())) {
            return;
        }
        self.children.push(child);
    }
}

/// Read one CST node object and all its descendants without recursion: `parents` holds
/// the nodes whose `children` array is open.
fn read_cst_node(sc: &mut Scanner<'_>, trivia_kinds: &[&str]) -> Result<CstNode, String> {
    let mut parents: Vec<NodeBuilder> = Vec::new();
    let mut cur = NodeBuilder::default();
    let mut first = true;
    sc.expect(b'{')?;
    loop {
        sc.ws();
        if sc.eat(b'}') {
            let node = cur.finish()?;
            let Some(mut parent) = parents.pop() else {
                return Ok(node);
            };
            parent.push_child(node, trivia_kinds);
            sc.ws();
            if sc.eat(b',') {
                sc.ws();
                sc.expect(b'{')?;
                parents.push(parent);
                cur = NodeBuilder::default();
                first = true;
            } else {
                sc.expect(b']')?;
                cur = parent;
                first = false;
            }
            continue;
        }
        if !first {
            sc.expect(b',')?;
            sc.ws();
        }
        first = false;
        let key = sc.string()?;
        sc.ws();
        sc.expect(b':')?;
        sc.ws();
        match key.as_str() {
            "type" => cur.ty = Some(sc.string()?),
            "kind" => cur.kind = sc.opt_string()?.unwrap_or_default(),
            "label" => cur.label = sc.opt_string()?,
            "text" => cur.text = sc.opt_string()?.unwrap_or_default(),
            "range" => cur.span = read_range(sc)?,
            "children" => {
                sc.expect(b'[')?;
                sc.ws();
                if !sc.eat(b']') {
                    sc.expect(b'{')?;
                    parents.push(std::mem::take(&mut cur));
                    first = true;
                }
            }
            other => {
                return Err(format!(
                    "unexpected CST node key '{other}' at byte {}",
                    sc.i
                ));
            }
        }
    }
}

/// `{"start":{..},"end":{..}}`.
fn read_range(sc: &mut Scanner<'_>) -> Result<Span, String> {
    let mut span = Span::default();
    sc.object_fields(|sc, key| {
        match key {
            "start" => span.start = read_pos(sc)?,
            "end" => span.end = read_pos(sc)?,
            other => return Err(format!("unexpected range key '{other}'")),
        }
        Ok(())
    })?;
    Ok(span)
}

/// `{"offset":n,"line":n,"column":n}`.
fn read_pos(sc: &mut Scanner<'_>) -> Result<Pos, String> {
    let mut pos = Pos::default();
    sc.object_fields(|sc, key| {
        let n = sc.number_usize()?;
        match key {
            "offset" => pos.offset = n,
            "line" => pos.line = n,
            "column" => pos.column = n,
            other => return Err(format!("unexpected position key '{other}'")),
        }
        Ok(())
    })?;
    Ok(pos)
}

/// A cursor over a JSON text.
struct Scanner<'a> {
    s: &'a str,
    i: usize,
}

impl Scanner<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.as_bytes().get(self.i).copied()
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }

    fn eat(&mut self, b: u8) -> bool {
        if self.peek() == Some(b) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn eat_literal(&mut self, lit: &str) -> bool {
        if self.s.as_bytes()[self.i..].starts_with(lit.as_bytes()) {
            self.i += lit.len();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, b: u8) -> Result<(), String> {
        if self.eat(b) {
            Ok(())
        } else {
            Err(format!("expected '{}' at byte {}", b as char, self.i))
        }
    }

    /// Read the fields of an object, calling `field` with the cursor on each value.
    fn object_fields(
        &mut self,
        mut field: impl FnMut(&mut Self, &str) -> Result<(), String>,
    ) -> Result<(), String> {
        self.expect(b'{')?;
        let mut first = true;
        loop {
            self.ws();
            if self.eat(b'}') {
                return Ok(());
            }
            if !first {
                self.expect(b',')?;
                self.ws();
            }
            first = false;
            let key = self.string()?;
            self.ws();
            self.expect(b':')?;
            self.ws();
            field(self, &key)?;
        }
    }

    fn number_usize(&mut self) -> Result<usize, String> {
        let start = self.i;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.i += 1;
        }
        self.s[start..self.i]
            .parse::<usize>()
            .map_err(|_| format!("expected a non-negative integer at byte {start}"))
    }

    fn opt_string(&mut self) -> Result<Option<String>, String> {
        if self.eat_literal("null") {
            Ok(None)
        } else {
            self.string().map(Some)
        }
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self
            .s
            .get(self.i..self.i + 4)
            .ok_or_else(|| format!("truncated \\u escape at byte {}", self.i))?;
        let v =
            u32::from_str_radix(h, 16).map_err(|_| format!("bad \\u escape at byte {}", self.i))?;
        self.i += 4;
        Ok(v)
    }

    fn string(&mut self) -> Result<String, String> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let start = self.i;
            while matches!(self.peek(), Some(b) if b != b'"' && b != b'\\' && b >= 0x20) {
                self.i += 1;
            }
            out.push_str(&self.s[start..self.i]);
            match self.peek() {
                Some(b'"') => {
                    self.i += 1;
                    return Ok(out);
                }
                Some(b'\\') => {
                    self.i += 1;
                    let esc = self.peek().ok_or("unterminated string")?;
                    self.i += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.hex4()?;
                            let cp = if (0xD800..0xDC00).contains(&hi) {
                                if !self.eat_literal("\\u") {
                                    return Err(format!("lone surrogate at byte {}", self.i));
                                }
                                let lo = self.hex4()?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return Err(format!("bad surrogate pair at byte {}", self.i));
                                }
                                0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00)
                            } else {
                                hi
                            };
                            let ch = char::from_u32(cp)
                                .ok_or_else(|| format!("bad code point at byte {}", self.i))?;
                            out.push(ch);
                        }
                        _ => return Err(format!("bad escape at byte {}", self.i - 1)),
                    }
                }
                _ => return Err(format!("unterminated string at byte {}", self.i)),
            }
        }
    }

    /// Skip one JSON value of any depth, matching brackets with an explicit stack.
    fn skip_value(&mut self) -> Result<(), String> {
        let mut open: Vec<u8> = Vec::new();
        loop {
            self.ws();
            match self.peek() {
                Some(b'"') => {
                    self.string()?;
                }
                Some(b @ (b'[' | b'{')) => {
                    self.i += 1;
                    open.push(if b == b'[' { b']' } else { b'}' });
                    continue;
                }
                Some(b @ (b']' | b'}')) => {
                    if open.pop() != Some(b) {
                        return Err(format!("unbalanced '{}' at byte {}", b as char, self.i));
                    }
                    self.i += 1;
                }
                Some(b',' | b':') if !open.is_empty() => {
                    self.i += 1;
                    continue;
                }
                Some(b'-' | b'0'..=b'9' | b't' | b'f' | b'n') => {
                    while matches!(
                        self.peek(),
                        Some(b'-' | b'+' | b'.' | b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z')
                    ) {
                        self.i += 1;
                    }
                }
                _ => return Err(format!("unexpected value at byte {}", self.i)),
            }
            if open.is_empty() {
                return Ok(());
            }
        }
    }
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

/// Error message for an expression, or a statement, that a frontend cannot lower (ADR 0307):
/// `<line>:<column>: unsupported expression `<kind>``. The CLI prefixes it with `<file>:`.
#[must_use]
pub fn unsupported_expression(node: &CstNode) -> String {
    unsupported_form(node, "expression", &node.kind)
}

/// Error message for a pattern that a frontend cannot lower (ADR 0307), like
/// [`unsupported_expression`].
#[must_use]
pub fn unsupported_pattern(node: &CstNode) -> String {
    unsupported_form(node, "pattern", &node.kind)
}

/// Error message for the literal `node` that a frontend cannot read (ADR 0313):
/// `<line>:<column>: unsupported literal `<rule>``.
#[must_use]
pub fn unsupported_literal(node: &CstNode) -> String {
    unsupported_form(node, "literal", &node.kind)
}

/// Error message for the operator `node` that a frontend cannot lower (ADR 0307):
/// `<line>:<column>: unsupported operator `<operator>``.
#[must_use]
pub fn unsupported_operator(node: &CstNode) -> String {
    unsupported_form(node, "operator", node.collect_text().trim())
}

fn unsupported_form(node: &CstNode, what: &str, name: &str) -> String {
    format!(
        "{}:{}: unsupported {what} `{name}`",
        node.span.start.line, node.span.start.column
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

/// Drop a tree with an explicit stack, so that deep trees do not overflow the stack
/// (ADR 0059).
impl Drop for CstNode {
    fn drop(&mut self) {
        let mut stack = std::mem::take(&mut self.children);
        while let Some(mut node) = stack.pop() {
            stack.append(&mut node.children);
        }
    }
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
