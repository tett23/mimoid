//! Structured evidence verification for expression-position `%runElab` (root ADR 0440).
//!
//! Mimoid never executes `Elab` actions, never scrapes `:di` diagnostics, and never loads
//! unverified TTC files. Instead, an isolated pinned reference stage may supply a structured
//! evidence manifest whose entries carry pinned version/hash metadata, an exact source span,
//! binding IDs for free local variables, canonical visible global references, and a term in
//! Mimoid's closed subset AST.

use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

/// 1-based inclusive-start / exclusive-end source span matching `CstNode::span`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ElabSpan {
    pub start_line: usize,
    pub start_col: usize,
    pub end_line: usize,
    pub end_col: usize,
}

impl ElabSpan {
    pub fn from_node(node: &CstNode) -> Self {
        Self {
            start_line: node.span.start.line,
            start_col: node.span.start.column,
            end_line: node.span.end.line,
            end_col: node.span.end.column,
        }
    }
}

/// Expected binding metadata for a free local variable referenced by an elaborated term.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalBindingExpect {
    pub name: String,
    /// Binding position (e.g. CST start offset) or binder ID identifying the exact lexical binder.
    pub binding_id: usize,
    pub erased: bool,
}

/// Subset AST admitted for checked expression-position `%runElab` evidence (ADR 0440).
/// Structurally forbids nested `%runElab` and arbitrary `Elab` actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ElabTerm {
    Int(i64),
    Nat(u64),
    Bool(bool),
    Str(String),
    Unit,
    Local {
        name: String,
        binding_id: usize,
    },
    Global(String),
    Ctor {
        sym: String,
        args: Vec<ElabTerm>,
    },
    App {
        func: Box<ElabTerm>,
        args: Vec<ElabTerm>,
    },
    Let {
        name: String,
        binding_id: usize,
        erased: bool,
        value: Box<ElabTerm>,
        body: Box<ElabTerm>,
    },
    Lam {
        param: String,
        binding_id: usize,
        body: Box<ElabTerm>,
    },
    List(Vec<ElabTerm>),
}

/// One verified `%runElab` expression evidence record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElabEvidenceEntry {
    pub source_file: String,
    pub input_sha256: String,
    pub deps_sha256: String,
    pub span: ElabSpan,
    pub orig_expr_sha256: String,
    pub term_sha256: String,
    pub ty_sha256: String,
    pub ty: Ty,
    pub local_bindings: Vec<LocalBindingExpect>,
    pub global_refs: Vec<String>,
    pub term: ElabTerm,
}

/// Complete manifest emitted by an approved pinned reference elaboration stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ElabEvidenceManifest {
    pub ref_version: String,
    pub ref_binary_sha256: String,
    pub stage_approval: String,
    pub entries: Vec<ElabEvidenceEntry>,
}

/// Per-compilation verification context pinning the reference compiler, input, and dependencies.
#[derive(Clone, Debug)]
pub struct ElabContext {
    pub manifest: ElabEvidenceManifest,
    pub expected_ref_version: String,
    pub expected_ref_binary_sha256: String,
    pub source_file: String,
    pub source_bytes: String,
    pub input_sha256: String,
    pub deps_sha256: String,
}

impl ElabContext {
    /// Verify the manifest entry corresponding to `node` (an expression-position `%runElab`).
    ///
    /// Enforces pinned compiler identity, valid hashes, non-empty stage approval, exact 1:1
    /// occurrence span match, exact original expression hash, term/type hashes, and binding
    /// IDs for free local variables. Returns the entry index and reference so the caller can
    /// verify no unconsumed entries remain for `self.source_file`.
    pub(super) fn verify_entry_for_node(
        &self,
        node: &CstNode,
        local_ids: &BTreeMap<String, usize>,
        erased_locals: &BTreeSet<String>,
    ) -> Result<(usize, &ElabEvidenceEntry), String> {
        let line = node.span.start.line;
        let col = node.span.start.column;
        let fail = |msg: &str| Err(format!("{line}:{col}: {msg}"));

        let m = &self.manifest;
        if m.ref_version.trim().is_empty() || m.ref_version != self.expected_ref_version {
            return fail("`%runElab` evidence reference version mismatch");
        }
        if !is_sha256_hex(&m.ref_binary_sha256)
            || !is_sha256_hex(&self.expected_ref_binary_sha256)
            || m.ref_binary_sha256 != self.expected_ref_binary_sha256
        {
            return fail("`%runElab` evidence reference binary hash mismatch");
        }
        if m.stage_approval.trim().is_empty() {
            return fail("`%runElab` evidence is missing stage approval");
        }

        let span = ElabSpan::from_node(node);
        let matches: Vec<(usize, &ElabEvidenceEntry)> = m
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.source_file == self.source_file && e.span == span)
            .collect();
        let [(idx, entry)] = matches.as_slice() else {
            return if matches.is_empty() {
                fail("missing `%runElab` evidence for expression site")
            } else {
                fail("ambiguous duplicate `%runElab` evidence for expression site")
            };
        };

        if !is_sha256_hex(&entry.input_sha256) || entry.input_sha256 != self.input_sha256 {
            return fail("`%runElab` evidence input hash mismatch");
        }
        if !is_sha256_hex(&entry.deps_sha256) || entry.deps_sha256 != self.deps_sha256 {
            return fail("`%runElab` evidence dependency hash mismatch");
        }
        let start = node.span.start.offset;
        let end = node.span.end.offset;
        let Some(orig_slice) = self.source_bytes.get(start..end) else {
            return fail("`%runElab` expression span is out of bounds");
        };
        let actual_orig_hash = sha256_hex(orig_slice.as_bytes());
        if !is_sha256_hex(&entry.orig_expr_sha256) || entry.orig_expr_sha256 != actual_orig_hash {
            return fail("`%runElab` evidence original expression hash mismatch");
        }
        let actual_term_hash = sha256_hex(encode_term(&entry.term).as_bytes());
        if !is_sha256_hex(&entry.term_sha256) || entry.term_sha256 != actual_term_hash {
            return fail("`%runElab` evidence term hash mismatch");
        }
        let actual_ty_hash = sha256_hex(entry.ty.encode().as_bytes());
        if !is_sha256_hex(&entry.ty_sha256) || entry.ty_sha256 != actual_ty_hash {
            return fail("`%runElab` evidence type hash mismatch");
        }

        // Verify expected local bindings against the current lexical scope (ADR 0440 I2).
        let mut expected_locals: BTreeMap<&str, &LocalBindingExpect> = BTreeMap::new();
        for b in &entry.local_bindings {
            if expected_locals.insert(b.name.as_str(), b).is_some() {
                return fail("`%runElab` evidence declares duplicate local binding");
            }
            if b.erased || erased_locals.contains(&b.name) {
                return fail(&format!(
                    "`%runElab` evidence references erased local `{}`",
                    b.name
                ));
            }
            match local_ids.get(&b.name) {
                Some(&actual_id) if actual_id == b.binding_id => {}
                Some(_) => {
                    return fail(&format!(
                        "`%runElab` evidence binding mismatch for local `{}`",
                        b.name
                    ));
                }
                None => {
                    return fail(&format!(
                        "`%runElab` evidence references unbound local `{}`",
                        b.name
                    ));
                }
            }
        }

        // Walk the subset term to ensure all free local refs match `expected_locals` and
        // all global refs are declared in `entry.global_refs`.
        let declared_globals: BTreeSet<&str> =
            entry.global_refs.iter().map(String::as_str).collect();
        validate_term_refs(
            &entry.term,
            &expected_locals,
            &BTreeMap::new(),
            &BTreeSet::new(),
            &declared_globals,
        )
        .map_err(|msg| format!("{line}:{col}: {msg}"))?;

        Ok((*idx, entry))
    }

    /// Reject any manifest entry for `self.source_file` that was never consumed by an actual
    /// `%runElab` expression occurrence in the file.
    pub(super) fn verify_all_consumed(&self, consumed: &BTreeSet<usize>) -> Result<(), String> {
        for (idx, entry) in self.manifest.entries.iter().enumerate() {
            if entry.source_file == self.source_file && !consumed.contains(&idx) {
                return Err(format!(
                    "{}:{}: unused `%runElab` evidence entry for `{}`",
                    entry.span.start_line, entry.span.start_col, entry.source_file
                ));
            }
        }
        Ok(())
    }
}

fn validate_term_refs(
    term: &ElabTerm,
    expected_free: &BTreeMap<&str, &LocalBindingExpect>,
    inner_bound: &BTreeMap<String, usize>,
    inner_erased: &BTreeSet<String>,
    declared_globals: &BTreeSet<&str>,
) -> Result<(), String> {
    match term {
        ElabTerm::Int(_)
        | ElabTerm::Nat(_)
        | ElabTerm::Bool(_)
        | ElabTerm::Str(_)
        | ElabTerm::Unit => Ok(()),
        ElabTerm::Local { name, binding_id } => {
            if let Some(&id) = inner_bound.get(name) {
                if inner_erased.contains(name) {
                    return Err(format!(
                        "`%runElab` evidence references erased local `{name}`"
                    ));
                }
                if id != *binding_id {
                    return Err(format!(
                        "`%runElab` evidence binding mismatch for local `{name}`"
                    ));
                }
                return Ok(());
            }
            match expected_free.get(name.as_str()) {
                Some(expect) if expect.binding_id == *binding_id && !expect.erased => Ok(()),
                Some(_) => Err(format!(
                    "`%runElab` evidence binding mismatch for local `{name}`"
                )),
                None => Err(format!(
                    "`%runElab` evidence references unbound local `{name}`"
                )),
            }
        }
        ElabTerm::Global(sym) => {
            if sym.contains("runElab") {
                return Err("nested `%runElab` is forbidden in evidence term".to_owned());
            }
            if !declared_globals.contains(sym.as_str()) {
                return Err(format!(
                    "`%runElab` evidence uses undeclared global `{sym}`"
                ));
            }
            Ok(())
        }
        ElabTerm::Ctor { sym, args } => {
            if sym.contains("runElab") {
                return Err("nested `%runElab` is forbidden in evidence term".to_owned());
            }
            if !declared_globals.contains(sym.as_str()) {
                return Err(format!(
                    "`%runElab` evidence uses undeclared constructor `{sym}`"
                ));
            }
            for a in args {
                validate_term_refs(
                    a,
                    expected_free,
                    inner_bound,
                    inner_erased,
                    declared_globals,
                )?;
            }
            Ok(())
        }
        ElabTerm::App { func, args } => {
            validate_term_refs(
                func,
                expected_free,
                inner_bound,
                inner_erased,
                declared_globals,
            )?;
            for a in args {
                validate_term_refs(
                    a,
                    expected_free,
                    inner_bound,
                    inner_erased,
                    declared_globals,
                )?;
            }
            Ok(())
        }
        ElabTerm::Let {
            name,
            binding_id,
            erased,
            value,
            body,
        } => {
            validate_term_refs(
                value,
                expected_free,
                inner_bound,
                inner_erased,
                declared_globals,
            )?;
            let mut next_bound = inner_bound.clone();
            next_bound.insert(name.clone(), *binding_id);
            let mut next_erased = inner_erased.clone();
            if *erased {
                next_erased.insert(name.clone());
            } else {
                next_erased.remove(name);
            }
            validate_term_refs(
                body,
                expected_free,
                &next_bound,
                &next_erased,
                declared_globals,
            )
        }
        ElabTerm::Lam {
            param,
            binding_id,
            body,
        } => {
            let mut next_bound = inner_bound.clone();
            next_bound.insert(param.clone(), *binding_id);
            let mut next_erased = inner_erased.clone();
            next_erased.remove(param);
            validate_term_refs(
                body,
                expected_free,
                &next_bound,
                &next_erased,
                declared_globals,
            )
        }
        ElabTerm::List(items) => {
            for item in items {
                validate_term_refs(
                    item,
                    expected_free,
                    inner_bound,
                    inner_erased,
                    declared_globals,
                )?;
            }
            Ok(())
        }
    }
}

/// Deterministic, injective encoding of `ElabTerm` used for SHA-256 verification.
pub fn encode_term(term: &ElabTerm) -> String {
    let mut out = String::new();
    encode_term_into(term, &mut out);
    out
}

fn push_str(out: &mut String, s: &str) {
    out.push_str(&format!("{}:{s}", s.len()));
}

fn encode_term_into(term: &ElabTerm, out: &mut String) {
    match term {
        ElabTerm::Int(n) => out.push_str(&format!("I{n};")),
        ElabTerm::Nat(n) => out.push_str(&format!("N{n};")),
        ElabTerm::Bool(b) => out.push(if *b { 'T' } else { 'F' }),
        ElabTerm::Str(s) => {
            out.push('S');
            push_str(out, s);
        }
        ElabTerm::Unit => out.push('U'),
        ElabTerm::Local { name, binding_id } => {
            out.push('L');
            push_str(out, name);
            out.push_str(&format!("@{binding_id};"));
        }
        ElabTerm::Global(sym) => {
            out.push('G');
            push_str(out, sym);
        }
        ElabTerm::Ctor { sym, args } => {
            out.push('C');
            push_str(out, sym);
            out.push_str(&format!("[{};", args.len()));
            for a in args {
                encode_term_into(a, out);
            }
            out.push(']');
        }
        ElabTerm::App { func, args } => {
            out.push('A');
            encode_term_into(func, out);
            out.push_str(&format!("[{};", args.len()));
            for a in args {
                encode_term_into(a, out);
            }
            out.push(']');
        }
        ElabTerm::Let {
            name,
            binding_id,
            erased,
            value,
            body,
        } => {
            out.push('E');
            push_str(out, name);
            out.push_str(&format!("@{binding_id}:{}", u8::from(*erased)));
            out.push(';');
            encode_term_into(value, out);
            encode_term_into(body, out);
        }
        ElabTerm::Lam {
            param,
            binding_id,
            body,
        } => {
            out.push('M');
            push_str(out, param);
            out.push_str(&format!("@{binding_id};"));
            encode_term_into(body, out);
        }
        ElabTerm::List(items) => {
            out.push_str(&format!("Q[{};", items.len()));
            for item in items {
                encode_term_into(item, out);
            }
            out.push(']');
        }
    }
}

/// True iff `node` is an expression-position `%runElab` (`P<'runElab'> Expr`).
pub(super) fn is_run_elab_expr(node: &CstNode) -> bool {
    node.kind == "Expr"
        && node.child_rule("Expr").is_some()
        && node.child_rule("Let").is_none()
        && node.child_rule("Rewrite").is_none()
        && node.child_rule("OpExpr").is_none()
        && node.collect_text().trim_start().starts_with("%runElab")
}

pub fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Pure-Rust FIPS 180-4 SHA-256 returning lowercase hex.
pub fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (input.len() as u64) * 8;
    let mut data = input.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in data.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn encode_term_distinguishes_shapes_and_binding_ids() {
        let a = ElabTerm::Local {
            name: "x".to_owned(),
            binding_id: 1,
        };
        let b = ElabTerm::Local {
            name: "x".to_owned(),
            binding_id: 2,
        };
        assert_ne!(encode_term(&a), encode_term(&b));
        assert_ne!(
            encode_term(&ElabTerm::Int(7)),
            encode_term(&ElabTerm::Nat(7))
        );
    }
}
