//! Shared `FrontendCoreModule` builder utilities across the 6 language frontends.

use mimoid::builtins::{MATCH_FAIL_BUILTIN, UNSUPPORTED_BUILTIN};
use mimoid::frontend_ir::{
    CycleMode, FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr, FrontendFunc,
    FrontendHandler, FrontendHostEffect, FrontendRecBinding, FrontendValType, IntKind,
    MCORE_IR_SCHEMA_VERSION_V2, PrimOp, Purity,
};
use std::collections::{BTreeMap, BTreeSet};

/// FNV-1a canonical tag generator matching our validated cross-module `MCOR` conventions.
#[must_use]
pub fn ctor_hash(name: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    1 + ((h & 0x0FFF_FFFF) % 90_000_000)
}

/// Sanitize a source identifier/path into a valid MCore symbol name.
#[must_use]
pub fn clean_sym(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '_' => out.push(ch),
            '/' | '.' => out.push_str("__"),
            '-' => out.push('_'),
            '+' => out.push_str("_plus"),
            '*' => out.push_str("_star"),
            '<' => out.push_str("_lt"),
            '>' => out.push_str("_gt"),
            '=' => out.push_str("_eq"),
            '!' => out.push_str("_bang"),
            '~' => out.push_str("_tilde"),
            '@' => out.push_str("_at_"),
            '$' => out.push_str("_dlr_"),
            '?' => out.push_str("_q"),
            '(' => out.push_str("_lp_"),
            ')' => out.push_str("_rp_"),
            c => {
                use std::fmt::Write;
                let _ = write!(out, "_u{}_", c as u32);
            }
        }
    }
    if out.is_empty() {
        return "_empty".to_owned();
    }
    if out.as_bytes()[0].is_ascii_digit() {
        out.insert(0, '_');
    }
    out
}

/// Registry of constructors ensuring consistent `(tag, arity)` across functions and modules.
#[derive(Debug, Default, Clone)]
pub struct CtorRegistry {
    pub ctors: BTreeMap<String, (u32, usize)>,
}

impl CtorRegistry {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register_fixed(&mut self, name: impl Into<String>, tag: u32, arity: usize) {
        self.ctors.insert(name.into(), (tag, arity));
    }

    pub fn get_or_register(&mut self, name: &str, arity: usize) -> u32 {
        if let Some(&(tag, old_ar)) = self.ctors.get(name) {
            if arity > old_ar {
                self.ctors.insert(name.to_owned(), (tag, arity));
            }
            tag
        } else {
            let tag = ctor_hash(name);
            self.ctors.insert(name.to_owned(), (tag, arity));
            tag
        }
    }

    #[must_use]
    pub fn into_frontend_ctors(self) -> Vec<FrontendCtor> {
        self.ctors
            .into_iter()
            .map(|(name, (tag, arity))| FrontendCtor {
                name,
                tag,
                arity,
                field_names: (0..arity).map(|i| format!("f{i}")).collect(),
                field_types: vec![FrontendValType::Unknown; arity],
            })
            .collect()
    }
}

/// Standard `golem_host.rt_putstr` declaration used for stdout printing.
#[must_use]
pub fn rt_putstr_host_effect() -> FrontendHostEffect {
    FrontendHostEffect {
        eff: None,
        op: "rt_putstr".to_owned(),
        params: vec![FrontendValType::HeapPtr],
        ret: FrontendValType::Scalar,
        purity: Purity::MutOrHostEffect,
        import_module: Some("golem_host".to_owned()),
        import_name: Some("rt_putstr".to_owned()),
        metered: false,
    }
}

/// The declaration of the optional effect `golem_host.<op>` of the Haskell library (ADR 0137,
/// ADR 0140, ADR 0196). It returns a `Scalar`: a negative number is a failure.
#[must_use]
pub fn rt_host_effect(op: &str, params: &[FrontendValType]) -> FrontendHostEffect {
    FrontendHostEffect {
        eff: None,
        op: op.to_owned(),
        params: params.to_vec(),
        ret: FrontendValType::Scalar,
        purity: Purity::MutOrHostEffect,
        import_module: Some("golem_host".to_owned()),
        import_name: Some(op.to_owned()),
        metered: false,
    }
}

/// Fresh temporary name generator.
/// `Fresh::with_prefix` qualifies every name it makes (ADR 0052): pass
/// `names::generated_symbol(module, input_index, "")`.
#[derive(Debug, Default, Clone)]
pub struct Fresh {
    next: usize,
    qualifier: String,
}

impl Fresh {
    #[must_use]
    pub fn with_prefix(qualifier: impl Into<String>) -> Self {
        Self {
            next: 0,
            qualifier: qualifier.into(),
        }
    }

    #[must_use]
    pub fn fresh(&mut self, prefix: &str) -> String {
        let id = self.next;
        self.next += 1;
        format!("{}{prefix}_{id}", self.qualifier)
    }
}

#[must_use]
pub fn var(name: impl Into<String>) -> FrontendExpr {
    FrontendExpr::Var(name.into())
}

#[must_use]
pub fn int(v: i64) -> FrontendExpr {
    FrontendExpr::IntLit(v)
}

#[must_use]
pub fn bool_lit(b: bool) -> FrontendExpr {
    FrontendExpr::BoolLit(b)
}

#[must_use]
pub fn float_lit(v: f64) -> FrontendExpr {
    FrontendExpr::FloatLit(v)
}

#[must_use]
pub fn str_lit(s: impl Into<String>) -> FrontendExpr {
    FrontendExpr::StrLit(s.into())
}

#[must_use]
pub fn unit() -> FrontendExpr {
    FrontendExpr::UnitLit
}

#[must_use]
pub fn let_in(name: impl Into<String>, value: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Let {
        name: name.into(),
        value: Box::new(value),
        body: Box::new(body),
        purity: None,
    }
}

#[must_use]
pub fn let_rec(
    bindings: Vec<(String, CycleMode, FrontendExpr)>,
    body: FrontendExpr,
) -> FrontendExpr {
    FrontendExpr::LetRec {
        bindings: bindings
            .into_iter()
            .map(|(name, cycle_mode, value)| FrontendRecBinding {
                name,
                cycle_mode,
                value: Box::new(value),
            })
            .collect(),
        body: Box::new(body),
    }
}

#[must_use]
pub fn prim(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    prim_of_kind(op, IntKind::Unresolved, args)
}

/// The operation `op`, which is of `kind` when it is one of those that have an integer kind
/// (root ADR 0471).
#[must_use]
pub fn prim_of_kind(op: PrimOp, kind: IntKind, args: Vec<FrontendExpr>) -> FrontendExpr {
    let kind = if op.has_int_kind() {
        kind
    } else {
        IntKind::Unresolved
    };
    FrontendExpr::Prim { op, kind, args }
}

/// The operation `op`, whose operands are 64-bit integers if it is an integer operation.
#[must_use]
pub fn prim_w64(op: PrimOp, args: Vec<FrontendExpr>) -> FrontendExpr {
    prim_of_kind(op, IntKind::Wrap64, args)
}

/// [`prim_w64`] on one operand.
#[must_use]
pub fn w1(op: PrimOp, x: FrontendExpr) -> FrontendExpr {
    prim_w64(op, vec![x])
}

/// [`prim_w64`] on two operands.
#[must_use]
pub fn w2(op: PrimOp, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    prim_w64(op, vec![x, y])
}

#[must_use]
pub fn p1(op: PrimOp, x: FrontendExpr) -> FrontendExpr {
    prim(op, vec![x])
}

#[must_use]
pub fn p2(op: PrimOp, x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    prim(op, vec![x, y])
}

#[must_use]
pub fn and(x: FrontendExpr, y: FrontendExpr) -> FrontendExpr {
    if_else(x, y, bool_lit(false))
}

/// Bind `e` to a fresh name and build the body from it.
#[must_use]
pub fn bind(
    f: &mut Fresh,
    e: FrontendExpr,
    body: impl FnOnce(&mut Fresh, &str) -> FrontendExpr,
) -> FrontendExpr {
    let n = f.fresh("_x");
    let b = body(f, &n);
    let_in(n.clone(), e, b)
}

/// The value of the mutable cell in the variable `cell`.
#[must_use]
pub fn get(cell: &str) -> FrontendExpr {
    p1(PrimOp::RefGet, var(cell))
}

/// Puts `v` in the mutable cell in the variable `cell`.
#[must_use]
pub fn set(cell: &str, v: FrontendExpr) -> FrontendExpr {
    p2(PrimOp::RefSet, var(cell), v)
}

/// `e1; e2; ...; last`.
pub fn seq(f: &mut Fresh, es: Vec<FrontendExpr>, last: FrontendExpr) -> FrontendExpr {
    es.into_iter().rev().fold(last, |acc, e| {
        let n = f.fresh("_s");
        let_in(n, e, acc)
    })
}

/// A fresh mutable cell with `init`.
pub fn cell(
    f: &mut Fresh,
    init: FrontendExpr,
    body: impl FnOnce(&mut Fresh, &str) -> FrontendExpr,
) -> FrontendExpr {
    bind(f, p1(PrimOp::RefNew, init), body)
}

#[must_use]
pub fn if_else(cond: FrontendExpr, then_br: FrontendExpr, else_br: FrontendExpr) -> FrontendExpr {
    FrontendExpr::If {
        cond: Box::new(cond),
        then_br: Box::new(then_br),
        else_br: Box::new(else_br),
    }
}

#[must_use]
pub fn app(func: impl Into<String>, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::App {
        func: func.into(),
        args,
        is_tail: false,
    }
}

#[must_use]
pub fn make_con(tag: u32, ctor_name: impl Into<String>, fields: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::MakeCon {
        tag,
        ctor_name: ctor_name.into(),
        fields,
    }
}

#[must_use]
pub fn closure(func: impl Into<String>, captures: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Closure {
        func: func.into(),
        captures,
    }
}

#[must_use]
pub fn call_closure(clo: FrontendExpr, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::CallClosure {
        closure: Box::new(clo),
        args,
        is_tail: false,
    }
}

#[must_use]
pub fn case_expr(
    scrutinee: FrontendExpr,
    alts: Vec<FrontendAlt>,
    default: Option<FrontendExpr>,
) -> FrontendExpr {
    FrontendExpr::Case {
        scrutinee: Box::new(scrutinee),
        alts,
        default: default.map(Box::new),
    }
}

#[must_use]
pub fn join_expr(
    name: impl Into<String>,
    params: Vec<String>,
    body: FrontendExpr,
    cont: FrontendExpr,
) -> FrontendExpr {
    FrontendExpr::Join {
        name: name.into(),
        params,
        body: Box::new(body),
        cont: Box::new(cont),
    }
}

#[must_use]
pub fn jump_expr(name: impl Into<String>, args: Vec<FrontendExpr>) -> FrontendExpr {
    FrontendExpr::Jump {
        name: name.into(),
        args,
    }
}

#[must_use]
pub fn host_call(
    eff: Option<String>,
    op: impl Into<String>,
    args: Vec<FrontendExpr>,
) -> FrontendExpr {
    FrontendExpr::HostCall {
        eff,
        op: op.into(),
        args,
    }
}

#[must_use]
pub fn perform(
    eff: Option<String>,
    op: impl Into<String>,
    args: Vec<FrontendExpr>,
) -> FrontendExpr {
    FrontendExpr::Perform {
        eff,
        op: op.into(),
        effect_key: None,
        args,
    }
}

#[must_use]
pub fn rt_putstr(expr: FrontendExpr) -> FrontendExpr {
    host_call(None, "rt_putstr", vec![expr])
}

#[must_use]
pub fn rt_println(expr: FrontendExpr, fresh: &mut Fresh) -> FrontendExpr {
    let pv = fresh.fresh("_pr");
    let_in(
        pv,
        rt_putstr(prim(PrimOp::Append, vec![expr, str_lit("\n")])),
        unit(),
    )
}

#[must_use]
pub fn handle_expr(
    body: FrontendExpr,
    handlers: Vec<FrontendHandler>,
    ret: Option<(String, Box<FrontendExpr>)>,
) -> FrontendExpr {
    FrontendExpr::Handle {
        body: Box::new(body),
        handlers,
        ret,
    }
}

#[must_use]
pub fn while_loop(cond: FrontendExpr, body: FrontendExpr) -> FrontendExpr {
    FrontendExpr::While {
        cond: Box::new(cond),
        body: Box::new(body),
    }
}

#[must_use]
pub fn try_catch(
    body: FrontendExpr,
    catch_var: impl Into<String>,
    handler: FrontendExpr,
) -> FrontendExpr {
    FrontendExpr::TryCatch {
        body: Box::new(body),
        catch_var: catch_var.into(),
        handler: Box::new(handler),
    }
}

#[must_use]
pub fn throw_expr(val: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Throw(Box::new(val))
}

#[must_use]
pub fn resume_expr(val: FrontendExpr) -> FrontendExpr {
    FrontendExpr::Resume(Box::new(val))
}

/// Stop the program, because no pattern matches (ADR 0308). No handler of the program catches this,
/// and `Throw` keeps the failure when the result is not used.
#[must_use]
pub fn match_fail() -> FrontendExpr {
    throw_expr(FrontendExpr::BuiltinCall {
        name: MATCH_FAIL_BUILTIN.to_owned(),
        args: Vec::new(),
    })
}

/// Write `msg` and stop the program, because mimoid does not implement what the program needs.
/// No handler of the program catches this (ADR 0259).
#[must_use]
pub fn unsupported(fresh: &mut Fresh, msg: &str) -> FrontendExpr {
    unsupported_text(fresh, str_lit(format!("{msg}\n")))
}

/// [`unsupported`] with a line that the program computes.
#[must_use]
pub fn unsupported_text(fresh: &mut Fresh, line: FrontendExpr) -> FrontendExpr {
    let stop = FrontendExpr::BuiltinCall {
        name: UNSUPPORTED_BUILTIN.to_owned(),
        args: Vec::new(),
    };
    let_in(fresh.fresh("_unsupported"), rt_putstr(line), stop)
}

/// Build the function of an unimplemented external declaration (ADR 0107): it stops the program
/// with `tag` when it is called.
#[must_use]
pub fn stub_extern_func(fresh: &mut Fresh, sym: &str, arity: usize, tag: &str) -> FrontendFunc {
    let params = (0..arity)
        .map(|i| fresh.fresh(&format!("_stub{i}")))
        .collect();
    let body = unsupported(fresh, tag);
    simple_fn(sym, true, params, body)
}

#[must_use]
pub fn simple_fn(
    name: impl Into<String>,
    is_pub: bool,
    params: Vec<String>,
    body: FrontendExpr,
) -> FrontendFunc {
    let n = params.len();
    FrontendFunc {
        name: name.into(),
        is_pub,
        params,
        param_types: vec![FrontendValType::Unknown; n],
        ret_type: FrontendValType::Unknown,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: mimoid::frontend_ir::InlineHint::None,
        body,
    }
}

/// Build `mimoid_entry() -> Scalar(0)` that invokes `entry_fn()` and discards its return value.
#[must_use]
pub fn make_mimoid_entry(entry_fn: &str) -> FrontendFunc {
    FrontendFunc {
        name: "mimoid_entry".to_owned(),
        is_pub: true,
        params: Vec::new(),
        param_types: Vec::new(),
        ret_type: FrontendValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: mimoid::frontend_ir::InlineHint::None,
        body: try_catch(
            let_in("_entry_res", app(entry_fn, Vec::new()), int(0)),
            "_uncaught",
            let_in("_printed", rt_putstr(var("_uncaught")), int(1)),
        ),
    }
}

/// Finalize a `FrontendCoreModule` (v2 schema, `rt_putstr` declared by default).
#[must_use]
pub fn make_module(
    source_lang: &str,
    ctors: CtorRegistry,
    funcs: Vec<FrontendFunc>,
) -> FrontendCoreModule {
    FrontendCoreModule {
        origins: Vec::new(),
        cafs: Vec::new(),
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some(source_lang.to_owned()),
        ctors: ctors.into_frontend_ctors(),
        builtins: Vec::new(),
        host_effects: vec![rt_putstr_host_effect()],
        funcs,
    }
}

/// Unescape the string escapes that ADR 0121 names. No frontend uses it: each language reads its
/// literals with its own rules in [`crate::escape`].
#[must_use]
pub fn unescape_string(inner: &str) -> String {
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some('\\') => out.push('\\'),
                Some('"') => out.push('"'),
                Some('\'') => out.push('\''),
                Some('0') => out.push('\0'),
                Some('x') => {
                    let h: String = chars.by_ref().take(2).collect();
                    if let Ok(v) = u8::from_str_radix(&h, 16) {
                        out.push(v as char);
                    }
                }
                Some(d) if d.is_ascii_digit() => {
                    let mut code = d as u32 - '0' as u32;
                    for _ in 0..2 {
                        if let Some(&next) = chars.peek()
                            && next.is_ascii_digit()
                        {
                            chars.next();
                            code = code * 10 + (next as u32 - '0' as u32);
                        } else {
                            break;
                        }
                    }
                    if let Some(ch) = char::from_u32(code) {
                        out.push(ch);
                    }
                }
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A string with the bytes `bytes`. A `StrLit` holds UTF-8, so other bytes are set one by one.
pub fn str_of_bytes(bytes: Vec<u8>, fresh: &mut Fresh) -> FrontendExpr {
    let bytes = match String::from_utf8(bytes) {
        Ok(s) => return str_lit(s),
        Err(e) => e.into_bytes(),
    };
    let buf = fresh.fresh("_lb");
    let body = bytes
        .iter()
        .enumerate()
        .rev()
        .fold(var(&buf), |body, (i, b)| {
            let args = vec![var(&buf), int(i as i64), int(i64::from(*b))];
            let_in(fresh.fresh("_lbs"), prim(PrimOp::BytesSet, args), body)
        });
    let new = prim(PrimOp::BytesNew, vec![int(bytes.len() as i64)]);
    let_in(buf, new, body)
}

fn decode_haskell_radix(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    radix: u32,
    first: Option<char>,
    label: &str,
) -> Result<u32, String> {
    let mut acc = match first {
        Some(c) => c.to_digit(radix),
        None => Some(0),
    };
    let mut has_digits = first.is_some();
    while let Some(&next) = chars.peek() {
        let Some(digit) = next.to_digit(radix) else {
            break;
        };
        chars.next();
        has_digits = true;
        acc = acc
            .and_then(|v| v.checked_mul(radix))
            .and_then(|v| v.checked_add(digit));
    }
    if !has_digits {
        return Err(format!(
            "invalid Haskell escape sequence: missing {label} digits"
        ));
    }
    acc.filter(|&n| n <= u32::from(char::MAX))
        .ok_or_else(|| format!("invalid Unicode code point in Haskell escape ({label})"))
}

const HASKELL_ASCII_ESCAPES: &[(&str, char)] = &[
    // 3-character mnemonics first for longest-match (e.g. SOH before SO).
    ("NUL", '\u{00}'),
    ("SOH", '\u{01}'),
    ("STX", '\u{02}'),
    ("ETX", '\u{03}'),
    ("EOT", '\u{04}'),
    ("ENQ", '\u{05}'),
    ("ACK", '\u{06}'),
    ("BEL", '\u{07}'),
    ("DLE", '\u{10}'),
    ("DC1", '\u{11}'),
    ("DC2", '\u{12}'),
    ("DC3", '\u{13}'),
    ("DC4", '\u{14}'),
    ("NAK", '\u{15}'),
    ("SYN", '\u{16}'),
    ("ETB", '\u{17}'),
    ("CAN", '\u{18}'),
    ("SUB", '\u{1A}'),
    ("ESC", '\u{1B}'),
    ("DEL", '\u{7F}'),
    // 2-character mnemonics.
    ("BS", '\u{08}'),
    ("HT", '\u{09}'),
    ("LF", '\u{0A}'),
    ("VT", '\u{0B}'),
    ("FF", '\u{0C}'),
    ("CR", '\u{0D}'),
    ("SO", '\u{0E}'),
    ("SI", '\u{0F}'),
    ("EM", '\u{19}'),
    ("FS", '\u{1C}'),
    ("GS", '\u{1D}'),
    ("RS", '\u{1E}'),
    ("US", '\u{1F}'),
    ("SP", '\u{20}'),
];

pub(crate) fn match_haskell_ascii_escape(
    first: char,
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> Option<char> {
    if !first.is_ascii_uppercase() {
        return None;
    }
    let mut probe = chars.clone();
    let second = probe.next()?;
    let third = probe.next();
    for &(name, ch) in HASKELL_ASCII_ESCAPES {
        let bytes = name.as_bytes();
        if bytes.len() == 3
            && first == char::from(bytes[0])
            && second == char::from(bytes[1])
            && third == Some(char::from(bytes[2]))
        {
            chars.next();
            chars.next();
            return Some(ch);
        }
        if bytes.len() == 2 && first == char::from(bytes[0]) && second == char::from(bytes[1]) {
            chars.next();
            return Some(ch);
        }
    }
    None
}

/// Unescape Haskell 98/2010 string/character escape sequences inside quotes.
///
/// The result is the code points of the text. A surrogate is kept as it is (ADR 0213).
///
/// # Errors
///
/// Returns an `Err` when an unknown escape sequence, unclosed string gap, or
/// a number above `0x10FFFF` is encountered.
pub fn unescape_haskell_string(inner: &str) -> Result<Vec<u32>, String> {
    let mut out = Vec::with_capacity(inner.len());
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(u32::from(c));
            continue;
        }
        match chars.next() {
            Some('n') => out.push(u32::from('\n')),
            Some('r') => out.push(u32::from('\r')),
            Some('t') => out.push(u32::from('\t')),
            Some('a') => out.push(u32::from('\x07')),
            Some('b') => out.push(u32::from('\x08')),
            Some('f') => out.push(u32::from('\x0C')),
            Some('v') => out.push(u32::from('\x0B')),
            Some('\\') => out.push(u32::from('\\')),
            Some('"') => out.push(u32::from('"')),
            Some('\'') => out.push(u32::from('\'')),
            Some('&') => {}
            Some(' ' | '\t' | '\r' | '\n') => {
                while matches!(chars.peek(), Some(' ' | '\t' | '\r' | '\n')) {
                    chars.next();
                }
                if chars.next() != Some('\\') {
                    return Err("invalid Haskell escape sequence: unclosed string gap".to_owned());
                }
            }
            Some(d) if d.is_ascii_digit() => {
                out.push(decode_haskell_radix(&mut chars, 10, Some(d), "decimal")?);
            }
            Some('x') => {
                out.push(decode_haskell_radix(&mut chars, 16, None, "hexadecimal")?);
            }
            Some('o') => {
                out.push(decode_haskell_radix(&mut chars, 8, None, "octal")?);
            }
            Some(other) => {
                if let Some(ch) = match_haskell_ascii_escape(other, &mut chars) {
                    out.push(u32::from(ch));
                } else {
                    return Err(format!("invalid Haskell escape sequence '\\{other}'"));
                }
            }
            None => {
                return Err("invalid Haskell escape sequence: trailing '\\'".to_owned());
            }
        }
    }
    Ok(out)
}

/// Build an arbitrary-depth `PrimOp::StrByteAt`-based string->list converter helper if needed,
/// using canonical ctor names `cons_ctor` (tag 2, arity 2) and `nil_ctor` (tag 1, arity 0).
#[must_use]
pub fn make_str_to_list_funcs(
    fn_name: &str,
    nil_ctor: &str,
    nil_tag: u32,
    cons_ctor: &str,
    cons_tag: u32,
) -> Vec<FrontendFunc> {
    let helper = format!("{fn_name}_loop");
    let loop_fn = simple_fn(
        &helper,
        false,
        vec!["s".to_owned(), "i".to_owned(), "acc".to_owned()],
        if_else(
            prim(PrimOp::Lt, vec![var("i"), int(0)]),
            var("acc"),
            app(
                &helper,
                vec![
                    var("s"),
                    prim(PrimOp::Sub, vec![var("i"), int(1)]),
                    make_con(
                        cons_tag,
                        cons_ctor,
                        vec![
                            prim(PrimOp::StrByteAt, vec![var("s"), var("i")]),
                            var("acc"),
                        ],
                    ),
                ],
            ),
        ),
    );
    let wrapper = simple_fn(
        fn_name,
        false,
        vec!["s".to_owned()],
        app(
            &helper,
            vec![
                var("s"),
                prim(
                    PrimOp::Sub,
                    vec![prim(PrimOp::StrLen, vec![var("s")]), int(1)],
                ),
                make_con(nil_tag, nil_ctor, Vec::new()),
            ],
        ),
    );
    vec![loop_fn, wrapper]
}

/// Build a canonical list-length helper (`list_len(xs, acc)`) using `cons_tag` and `nil_tag`.
#[must_use]
pub fn make_list_len_fn(
    fn_name: &str,
    nil_tag: u32,
    nil_ctor: &str,
    cons_tag: u32,
    cons_ctor: &str,
) -> FrontendFunc {
    simple_fn(
        fn_name,
        false,
        vec!["xs".to_owned(), "acc".to_owned()],
        case_expr(
            var("xs"),
            vec![
                FrontendAlt {
                    tag: nil_tag,
                    ctor_name: nil_ctor.to_owned(),
                    bindings: Vec::new(),
                    body: var("acc"),
                },
                FrontendAlt {
                    tag: cons_tag,
                    ctor_name: cons_ctor.to_owned(),
                    bindings: vec!["_hd".to_owned(), "tl".to_owned()],
                    body: app(
                        fn_name,
                        vec![var("tl"), prim(PrimOp::Add, vec![var("acc"), int(1)])],
                    ),
                },
            ],
            Some(var("acc")),
        ),
    )
}

/// Calls and closures in `e` of a function that `renames` has get its new name.
pub fn rename_func_refs_map(e: &mut FrontendExpr, renames: &BTreeMap<String, String>) {
    visit_mut(e, &mut |e| {
        if let FrontendExpr::App { func, .. } | FrontendExpr::Closure { func, .. } = e
            && let Some(new) = renames.get(func)
        {
            *func = new.clone();
        }
    });
}

fn visit_effect_arg_mut(
    arg: &mut mimoid::frontend_ir::EffectKeyArgExpr<FrontendExpr>,
    f: &mut dyn FnMut(&mut FrontendExpr),
) {
    use mimoid::frontend_ir::EffectKeyArgExpr;
    match arg {
        EffectKeyArgExpr::Type { args, .. } | EffectKeyArgExpr::Tuple(args) => {
            for child in args {
                visit_effect_arg_mut(child, f);
            }
        }
        EffectKeyArgExpr::FromValue { value, .. } | EffectKeyArgExpr::RuntimeWitness(value) => {
            visit_mut(value, f)
        }
        EffectKeyArgExpr::Literal(_) | EffectKeyArgExpr::EvidenceParam(_) => {}
    }
}

/// Applies `f` to `e` and to every expression in it.
pub fn visit_mut(e: &mut FrontendExpr, f: &mut dyn FnMut(&mut FrontendExpr)) {
    f(e);
    match e {
        FrontendExpr::Var(_)
        | FrontendExpr::IntLit(_)
        | FrontendExpr::BoolLit(_)
        | FrontendExpr::StrLit(_)
        | FrontendExpr::HostOpaqueLit { .. }
        | FrontendExpr::BigIntLit { .. }
        | FrontendExpr::FloatLit(_)
        | FrontendExpr::UnitLit
        | FrontendExpr::Erased => {}
        FrontendExpr::MakeEffectWitness { arg } => visit_effect_arg_mut(arg, f),
        FrontendExpr::Let { value, body, .. } | FrontendExpr::LetThunk { value, body, .. } => {
            visit_mut(value, f);
            visit_mut(body, f);
        }
        FrontendExpr::LetRec { bindings, body } => {
            for b in bindings {
                visit_mut(&mut b.value, f);
            }
            visit_mut(body, f);
        }
        FrontendExpr::Force(x) | FrontendExpr::Resume(x) | FrontendExpr::Throw(x) => {
            visit_mut(x, f)
        }
        FrontendExpr::Join { body, cont, .. } => {
            visit_mut(body, f);
            visit_mut(cont, f);
        }
        FrontendExpr::Jump { args, .. }
        | FrontendExpr::Prim { args, .. }
        | FrontendExpr::BuiltinCall { args, .. } => {
            for a in args {
                visit_mut(a, f);
            }
        }
        FrontendExpr::MakeCon { fields, .. } => {
            for x in fields {
                visit_mut(x, f);
            }
        }
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            visit_mut(scrutinee, f);
            for a in alts {
                visit_mut(&mut a.body, f);
            }
            if let Some(d) = default {
                visit_mut(d, f);
            }
        }
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            visit_mut(cond, f);
            visit_mut(then_br, f);
            visit_mut(else_br, f);
        }
        FrontendExpr::App { args, .. } => {
            for a in args {
                visit_mut(a, f);
            }
        }
        FrontendExpr::Closure { captures, .. } => {
            for c in captures {
                visit_mut(c, f);
            }
        }
        FrontendExpr::CallClosure { closure, args, .. } => {
            visit_mut(closure, f);
            for a in args {
                visit_mut(a, f);
            }
        }
        FrontendExpr::HostCall { args, .. } => {
            for a in args {
                visit_mut(a, f);
            }
        }
        FrontendExpr::Perform {
            args, effect_key, ..
        } => {
            for a in args {
                visit_mut(a, f);
            }
            if let Some(key) = effect_key {
                for arg in &mut key.args {
                    visit_effect_arg_mut(arg, f);
                }
            }
        }
        FrontendExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            visit_mut(body, f);
            for h in handlers {
                if let Some(mimoid::frontend_ir::EffectKeyMatchExpr::Exact(key)) =
                    &mut h.effect_match
                {
                    for arg in &mut key.args {
                        visit_effect_arg_mut(arg, f);
                    }
                }
                visit_mut(&mut h.body, f);
            }
            if let Some((_, r)) = ret {
                visit_mut(r, f);
            }
        }
        FrontendExpr::Assume { body, .. } => visit_mut(body, f),
        FrontendExpr::While { cond, body } => {
            visit_mut(cond, f);
            visit_mut(body, f);
        }
        FrontendExpr::TryCatch { body, handler, .. } => {
            visit_mut(body, f);
            visit_mut(handler, f);
        }
        FrontendExpr::RecordMake { fields } => {
            for (_, v) in fields {
                visit_mut(v, f);
            }
        }
        FrontendExpr::RecordGet { record, .. } => visit_mut(record, f),
        FrontendExpr::RecordSet { record, value, .. } => {
            visit_mut(record, f);
            visit_mut(value, f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code_points(s: &str) -> Vec<u32> {
        s.chars().map(u32::from).collect()
    }

    #[test]
    fn adr0100_i1_decode_haskell_variable_decimal_escapes() {
        assert_eq!(unescape_haskell_string(""), Ok(Vec::new()));
        assert_eq!(unescape_haskell_string(r"\0"), Ok(code_points("\u{0}")));
        assert_eq!(unescape_haskell_string(r"\255"), Ok(code_points("\u{ff}")));
        assert_eq!(unescape_haskell_string(r"\256"), Ok(code_points("\u{100}")));
        assert_eq!(unescape_haskell_string(r"\969"), Ok(code_points("\u{3c9}")));
        assert_eq!(unescape_haskell_string(r"\969\&1"), Ok(code_points("ω1")));
        assert_eq!(
            unescape_haskell_string(r"\1114111"),
            Ok(code_points("\u{10ffff}"))
        );
        assert_eq!(
            unescape_haskell_string(r#"\a\b\f\n\r\t\v\\\""#),
            Ok(code_points("\x07\x08\x0c\n\r\t\x0b\\\""))
        );
        assert_eq!(unescape_haskell_string(r"\'"), Ok(code_points("'")));
        assert_eq!(unescape_haskell_string(r"\x03c9"), Ok(code_points("ω")));
        assert_eq!(unescape_haskell_string(r"\o1711"), Ok(code_points("ω")));
        assert_eq!(
            unescape_haskell_string("a\\ \t\n\r \\b"),
            Ok(code_points("ab"))
        );
    }

    #[test]
    fn adr0100_i2_reject_out_of_range_and_preserve_three_digit_unescape() {
        let over_max = unescape_haskell_string(r"\1114112").unwrap_err();
        assert!(
            over_max.starts_with("invalid Unicode code point in Haskell escape"),
            "unexpected error: {over_max}"
        );
        let overflow = unescape_haskell_string(r"\9999999999999").unwrap_err();
        assert!(
            overflow.starts_with("invalid Unicode code point in Haskell escape"),
            "unexpected error: {overflow}"
        );
        let unknown = unescape_haskell_string(r"\q").unwrap_err();
        assert!(
            unknown.starts_with("invalid Haskell escape sequence"),
            "unexpected error: {unknown}"
        );
        let trailing = unescape_haskell_string(r"\").unwrap_err();
        assert!(
            trailing.starts_with("invalid Haskell escape sequence"),
            "unexpected error: {trailing}"
        );
        let empty_hex = unescape_haskell_string(r"\x").unwrap_err();
        assert!(
            empty_hex.starts_with("invalid Haskell escape sequence"),
            "unexpected error: {empty_hex}"
        );
        let empty_oct = unescape_haskell_string(r"\o").unwrap_err();
        assert!(
            empty_oct.starts_with("invalid Haskell escape sequence"),
            "unexpected error: {empty_oct}"
        );
        let unclosed_gap = unescape_haskell_string("\\   ").unwrap_err();
        assert!(
            unclosed_gap.starts_with("invalid Haskell escape sequence"),
            "unexpected error: {unclosed_gap}"
        );

        assert_eq!(unescape_string(r"\2331"), "\u{e9}1");
        assert_eq!(unescape_string(r"\0"), "\0");
    }

    #[test]
    fn adr0121_i1_unescape_string_decimal_unicode() {
        assert_eq!(unescape_string(r"\969"), "\u{03c9}");
        assert_eq!(unescape_string(r"\256"), "\u{0100}");
        assert_eq!(unescape_string(r"\2331"), "\u{e9}1");
        assert_eq!(unescape_string(r"\65a"), "Aa");
        assert_eq!(unescape_string(r"\0"), "\0");
    }

    #[test]
    fn adr0152_i4_decode_all_34_ascii_mnemonic_escapes() {
        let cases: &[(&str, char)] = &[
            (r"\NUL", '\u{00}'),
            (r"\SOH", '\u{01}'),
            (r"\STX", '\u{02}'),
            (r"\ETX", '\u{03}'),
            (r"\EOT", '\u{04}'),
            (r"\ENQ", '\u{05}'),
            (r"\ACK", '\u{06}'),
            (r"\BEL", '\u{07}'),
            (r"\BS", '\u{08}'),
            (r"\HT", '\u{09}'),
            (r"\LF", '\u{0A}'),
            (r"\VT", '\u{0B}'),
            (r"\FF", '\u{0C}'),
            (r"\CR", '\u{0D}'),
            (r"\SO", '\u{0E}'),
            (r"\SI", '\u{0F}'),
            (r"\DLE", '\u{10}'),
            (r"\DC1", '\u{11}'),
            (r"\DC2", '\u{12}'),
            (r"\DC3", '\u{13}'),
            (r"\DC4", '\u{14}'),
            (r"\NAK", '\u{15}'),
            (r"\SYN", '\u{16}'),
            (r"\ETB", '\u{17}'),
            (r"\CAN", '\u{18}'),
            (r"\EM", '\u{19}'),
            (r"\SUB", '\u{1A}'),
            (r"\ESC", '\u{1B}'),
            (r"\FS", '\u{1C}'),
            (r"\GS", '\u{1D}'),
            (r"\RS", '\u{1E}'),
            (r"\US", '\u{1F}'),
            (r"\SP", '\u{20}'),
            (r"\DEL", '\u{7F}'),
        ];
        assert_eq!(cases.len(), 34);
        for &(input, expected) in cases {
            assert_eq!(
                unescape_haskell_string(input),
                Ok(vec![u32::from(expected)]),
                "failed to decode {input}"
            );
        }

        // Longest match and trailing-character preservation.
        assert_eq!(unescape_haskell_string(r"\SOH"), Ok(code_points("\u{01}")));
        assert_eq!(unescape_haskell_string(r"\SOX"), Ok(code_points("\u{0E}X")));
        assert_eq!(
            unescape_haskell_string(r"\SO\&H"),
            Ok(code_points("\u{0E}H"))
        );
        assert_eq!(
            unescape_haskell_string(r"\SOHあ"),
            Ok(code_points("\u{01}あ"))
        );
        assert_eq!(
            unescape_haskell_string(r"\DC12"),
            Ok(code_points("\u{11}2"))
        );
    }

    #[test]
    fn adr0152_i5_reject_invalid_and_lowercase_ascii_escapes() {
        for invalid in [r"\del", r"\SX", r"\DC", r"\DC5", r"\D"] {
            let err = unescape_haskell_string(invalid).unwrap_err();
            assert!(
                err.starts_with("invalid Haskell escape sequence"),
                "unexpected error for {invalid}: {err}"
            );
        }
        // Existing non-Haskell unescape_string must remain unchanged.
        assert_eq!(unescape_string(r"\2331"), "\u{e9}1");
        assert_eq!(unescape_string(r"\0"), "\0");
    }
}
