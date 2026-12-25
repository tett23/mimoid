//! Syntax trees of the base library, made ahead of time (ADR 0197).
//!
//! `lib/M.cst` holds the tree of the text that CPP makes of `lib/M.hs`, as the grammar gives it:
//! before it is normalized (ADR 0223) and its instances are derived. A module whose text differs
//! with `MIMOID_FFI` (ADR 0184) also has `lib/M.ffi.cst` for that text, and one whose text differs
//! with `MIMOID_GHC_GENERICS` (ADR 0210) or `MIMOID_STM` (ADR 0251) has `lib/M.generics.cst` or
//! `lib/M.stm.cst`. The compiler reads the tree instead of parsing the text, as long as everything that the tree depends on is still the
//! same; otherwise it parses the text, which is slower and gives the same result.
//! `cargo run --example gen_base_trees` writes the files.

use crate::extensions::{LibraryForm, prepare_library};
use crate::lower::{HASKELL_GRAMMAR, parse_tree};
use crate::normalize::normalize_tree;
use crate::program::BASE_LIBRARY;
use mimoid_lang_common::peghs::{CstNode, Pos, Span};
use std::collections::HashMap;
use std::sync::OnceLock;

/// The files by their path below `lib`, without `.cst`, in order.
const TREES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/base_trees.rs"));

const MAGIC: &[u8] = b"MCST";
/// Changes with the layout of the file.
const FORMAT_VERSION: usize = 1;
/// Changes with the nodes that the tree keeps or leaves out.
const WRITER_VERSION: usize = 1;
/// The commit of libpeghs that `languages/common/link.rs` links.
const LIBPEGHS_COMMIT: &str = env!("LIBPEGHS_COMMIT");
/// The kind of a token that no rule of the grammar names.
const TEXT: &str = "TEXT";

// The second byte of a node: these flags, and the number of children in the upper half.
const TOKEN: u8 = 1;
const LABEL: u8 = 2;
/// The node does not start where the one before it ends; the distance follows.
const GAP: u8 = 4;
/// The node ends where its parent ends, and its length does not follow.
const TO_END: u8 = 8;
/// This many children or more: the number follows.
const MANY: usize = 15;

fn fnv1a64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The kinds that a node can have: the rules in the order of the grammar, then `TEXT`.
fn kinds() -> &'static [&'static str] {
    static KINDS: OnceLock<Vec<&str>> = OnceLock::new();
    KINDS.get_or_init(|| {
        let mut out: Vec<&str> = Vec::new();
        for line in HASKELL_GRAMMAR.lines() {
            let end = line.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
            let name = &line[..end.unwrap_or(line.len())];
            let is_rule = name.starts_with(|c: char| c.is_ascii_uppercase())
                && (line.contains("<-") || line.contains("::"));
            if is_rule && !out.contains(&name) {
                out.push(name);
            }
        }
        out.push(TEXT);
        out
    })
}

fn put(out: &mut Vec<u8>, mut n: usize) {
    while n > 0x7f {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put(out, s.len());
    out.extend(s.as_bytes());
}

/// Everything before the nodes: a tree is used only if all of it matches.
fn header(source: &str) -> Vec<u8> {
    static GRAMMAR_HASH: OnceLock<u64> = OnceLock::new();
    let grammar_hash = GRAMMAR_HASH.get_or_init(|| fnv1a64(HASKELL_GRAMMAR.as_bytes()));
    let mut out = MAGIC.to_vec();
    put(&mut out, FORMAT_VERSION);
    put(&mut out, WRITER_VERSION);
    put_str(&mut out, LIBPEGHS_COMMIT);
    out.extend(fnv1a64(source.as_bytes()).to_le_bytes());
    out.extend(grammar_hash.to_le_bytes());
    out
}

/// The file for the tree `root` of `source`.
///
/// # Errors
/// If a node has a kind that the grammar does not name, or a text that is not the text of its
/// range in `source`.
pub fn encode(source: &str, root: &CstNode) -> Result<Vec<u8>, String> {
    let index: HashMap<&str, usize> = kinds().iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let mut out = header(source);
    // Nodes to write, with the end of the node before each and the end of its parent.
    let mut stack = vec![(root, 0, source.len())];
    while let Some((n, before, parent_end)) = stack.pop() {
        let (start, end) = (n.span.start.offset, n.span.end.offset);
        let place = || format!("{} at line {}", n.kind, n.span.start.line);
        let kind = index
            .get(n.kind.as_str())
            .ok_or_else(|| format!("the grammar does not name {}", place()))?;
        let text = source.get(start..end);
        if text.is_none() || (n.is_token && text != Some(n.text.as_str())) {
            return Err(format!("the text differs from the source: {}", place()));
        }
        let is_rule = !n.is_token && n.text.is_empty();
        if !is_rule && !(n.is_token && n.children.is_empty()) {
            return Err(format!("neither a rule nor a token: {}", place()));
        }
        let gap = start
            .checked_sub(before)
            .ok_or_else(|| format!("starts before the end of the last node: {}", place()))?;
        let count = n.children.len();
        let mut second = (count.min(MANY) as u8) << 4;
        for (flag, on) in [
            (TOKEN, n.is_token),
            (LABEL, n.label.is_some()),
            (GAP, gap > 0),
            (TO_END, end == parent_end),
        ] {
            second |= if on { flag } else { 0 };
        }
        put(&mut out, *kind);
        out.push(second);
        if let Some(l) = &n.label {
            put_str(&mut out, l);
        }
        if gap > 0 {
            put(&mut out, gap);
        }
        if end != parent_end {
            put(&mut out, end - start);
        }
        if count >= MANY {
            put(&mut out, count);
        }
        let befores = std::iter::once(start).chain(n.children.iter().map(|c| c.span.end.offset));
        let first = stack.len();
        stack.extend(n.children.iter().zip(befores).map(|(c, b)| (c, b, end)));
        stack[first..].reverse();
    }
    Ok(out)
}

/// The tree in `file`, or `None` if the file is not that of `source` as this compiler would
/// write it.
pub fn decode(file: &[u8], source: &str) -> Option<CstNode> {
    let nodes = file.strip_prefix(header(source).as_slice())?;
    let lines: Vec<usize> = std::iter::once(0)
        .chain(source.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let mut r = Reader {
        bytes: nodes,
        source,
        is_ascii: source.is_ascii(),
        lines,
    };
    let mut parents: Vec<(CstNode, usize)> = Vec::new();
    let mut before = 0;
    loop {
        let parent_end = parents
            .last()
            .map_or(source.len(), |(p, _)| p.span.end.offset);
        let (mut node, mut children) = r.node(before, parent_end)?;
        before = if children > 0 {
            node.span.start.offset
        } else {
            node.span.end.offset
        };
        while children == 0 {
            let Some((mut parent, left)) = parents.pop() else {
                return r.bytes.is_empty().then_some(node);
            };
            before = node.span.end.offset;
            parent.children.push(node);
            (node, children) = (parent, left - 1);
        }
        parents.push((node, children));
    }
}

/// The path below `lib` of the tree of `module`, without `.cst`.
fn file_stem(module: &str, form: LibraryForm) -> String {
    format!("{}{}", module.replace('.', "/"), form.suffix())
}

fn embedded(stem: &str) -> Option<&'static [u8]> {
    let i = TREES.binary_search_by(|(n, _)| (*n).cmp(stem)).ok()?;
    Some(TREES[i].1)
}

/// The tree of `text`, the form `form` of the library module `module`. Without a tree of that
/// text, `parse` makes it.
pub(crate) fn library_tree(
    module: &str,
    form: LibraryForm,
    text: &str,
    parse: &mut dyn FnMut(&str) -> Result<CstNode, String>,
) -> Result<CstNode, String> {
    let tree = LibraryForm::WITH_TREES
        .into_iter()
        .filter(|f| form.has(*f))
        .filter_map(|f| embedded(&file_stem(module, f)))
        .find_map(|file| decode(file, text));
    tree.map_or_else(|| parse(text), prepare_tree)
}

/// The normalized tree of `text`: from `file` if that holds the tree of `text`, and else the one
/// that `parse` makes.
///
/// # Errors
/// Those of `parse` and of the normalization.
pub fn read_or_parse(
    file: &[u8],
    text: &str,
    parse: &mut dyn FnMut(&str) -> Result<CstNode, String>,
) -> Result<CstNode, String> {
    decode(file, text).map_or_else(|| parse(text), prepare_tree)
}

fn prepare_tree(mut tree: CstNode) -> Result<CstNode, String> {
    crate::magic_hash::unmark(&mut tree);
    normalize_tree(&mut tree)?;
    Ok(tree)
}

/// Every file that the base library should have: its path below `lib`, and its content.
///
/// # Errors
/// If a module does not parse, or [`encode`] fails.
pub fn library_files() -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut out = Vec::new();
    for (module, source) in BASE_LIBRARY {
        let in_module = |e: String| format!("in the base library module {module}: {e}");
        let plain = prepare_library(source, LibraryForm::PLAIN)
            .map_err(in_module)?
            .text;
        for form in LibraryForm::WITH_TREES {
            let text = prepare_library(source, form).map_err(in_module)?.text;
            if form != LibraryForm::PLAIN && text == plain {
                continue;
            }
            let tree = parse_tree(&text).map_err(in_module)?;
            let file = encode(&text, &tree).map_err(in_module)?;
            out.push((format!("{}.cst", file_stem(module, form)), file));
        }
    }
    Ok(out)
}

struct Reader<'a> {
    bytes: &'a [u8],
    source: &'a str,
    is_ascii: bool,
    /// The offset of the start of each line.
    lines: Vec<usize>,
}

impl<'a> Reader<'a> {
    fn number(&mut self) -> Option<usize> {
        let mut n = 0;
        for shift in (0..usize::BITS).step_by(7) {
            let (b, rest) = self.bytes.split_first()?;
            self.bytes = rest;
            n |= usize::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(n);
            }
        }
        None
    }

    fn string(&mut self) -> Option<&'a str> {
        let len = self.number()?;
        let (s, rest) = self.bytes.split_at_checked(len)?;
        self.bytes = rest;
        std::str::from_utf8(s).ok()
    }

    fn pos(&self, offset: usize) -> Pos {
        let line = self.lines.partition_point(|l| *l <= offset);
        Pos {
            offset,
            line,
            column: 1 + if self.is_ascii {
                offset - self.lines[line - 1]
            } else {
                self.source[self.lines[line - 1]..offset].chars().count()
            },
        }
    }

    /// The next node without its children, and the number of them. `before` is the end of the
    /// node before it, or the start of its parent.
    fn node(&mut self, before: usize, parent_end: usize) -> Option<(CstNode, usize)> {
        let kind = *kinds().get(self.number()?)?;
        let (second, rest) = self.bytes.split_first()?;
        self.bytes = rest;
        let has = |flag| second & flag != 0;
        let label = if has(LABEL) {
            Some(self.string()?.to_owned())
        } else {
            None
        };
        let gap = if has(GAP) { self.number()? } else { 0 };
        let start = before.checked_add(gap)?;
        let end = if has(TO_END) {
            parent_end
        } else {
            start.checked_add(self.number()?)?
        };
        let children = match usize::from(second >> 4) {
            MANY => self.number()?,
            n => n,
        };
        let text = self.source.get(start..end)?;
        let node = CstNode {
            is_token: has(TOKEN),
            kind: kind.to_owned(),
            label,
            text: if has(TOKEN) { text } else { "" }.to_owned(),
            span: Span {
                start: self.pos(start),
                end: self.pos(end),
            },
            children: Vec::new(),
        };
        Some((node, children))
    }
}
