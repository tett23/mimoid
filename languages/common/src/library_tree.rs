//! Syntax trees of the library of a frontend, made ahead of time (ADR 0484).
//!
//! A `.cst` file holds the tree of one text, as the grammar gives it. A compiler reads the tree
//! instead of parsing the text, as long as everything that the tree depends on is still the
//! same; otherwise it parses the text, which is slower and gives the same result. The format is
//! that of ADR 0257.

use crate::peghs::{CstNode, Pos, Span};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, io};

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

/// The format of the trees of one grammar.
pub struct TreeFormat {
    grammar_hash: u64,
    /// The kinds that a node can have: the rules in the order of the grammar, then `TEXT`.
    kinds: Vec<&'static str>,
}

impl TreeFormat {
    #[must_use]
    pub fn new(grammar: &'static str) -> Self {
        let mut kinds: Vec<&str> = Vec::new();
        for line in grammar.lines() {
            let end = line.find(|c: char| !c.is_ascii_alphanumeric() && c != '_');
            let name = &line[..end.unwrap_or(line.len())];
            let is_rule = name.starts_with(|c: char| c.is_ascii_uppercase())
                && (line.contains("<-") || line.contains("::"));
            if is_rule && !kinds.contains(&name) {
                kinds.push(name);
            }
        }
        kinds.push(TEXT);
        Self {
            grammar_hash: fnv1a64(grammar.as_bytes()),
            kinds,
        }
    }

    /// Everything before the nodes: a tree is used only if all of it matches.
    fn header(&self, text: &str) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        put(&mut out, FORMAT_VERSION);
        put(&mut out, WRITER_VERSION);
        put_str(&mut out, LIBPEGHS_COMMIT);
        out.extend(fnv1a64(text.as_bytes()).to_le_bytes());
        out.extend(self.grammar_hash.to_le_bytes());
        out
    }

    /// The file for the tree `root` of `text`.
    ///
    /// # Errors
    /// If a node has a kind that the grammar does not name, or a token that is not the text of its
    /// range in `text`.
    pub fn encode(&self, text: &str, root: &CstNode) -> Result<Vec<u8>, String> {
        let index: HashMap<&str, usize> = self
            .kinds
            .iter()
            .enumerate()
            .map(|(i, k)| (*k, i))
            .collect();
        let mut out = self.header(text);
        // Nodes to write, with the end of the node before each and the end of its parent.
        let mut stack = vec![(root, 0, text.len())];
        while let Some((n, before, parent_end)) = stack.pop() {
            let (start, end) = (n.span.start.offset, n.span.end.offset);
            let place = || format!("{} at line {}", n.kind, n.span.start.line);
            let kind = index
                .get(n.kind.as_str())
                .ok_or_else(|| format!("the grammar does not name {}", place()))?;
            let part = text.get(start..end);
            if part.is_none() || (n.is_token && part != Some(n.text.as_str())) {
                return Err(format!("the token differs from the text: {}", place()));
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
            let befores =
                std::iter::once(start).chain(n.children.iter().map(|c| c.span.end.offset));
            let first = stack.len();
            stack.extend(n.children.iter().zip(befores).map(|(c, b)| (c, b, end)));
            stack[first..].reverse();
        }
        Ok(out)
    }

    /// The tree in `file`, or `None` if the file is not that of `text` as this compiler would
    /// write it.
    pub fn decode(&self, file: &[u8], text: &str) -> Option<CstNode> {
        let nodes = file.strip_prefix(self.header(text).as_slice())?;
        let lines: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .collect();
        let mut r = Reader {
            kinds: &self.kinds,
            bytes: nodes,
            text,
            is_ascii: text.is_ascii(),
            lines,
        };
        let mut parents: Vec<(CstNode, usize)> = Vec::new();
        let mut before = 0;
        loop {
            let parent_end = parents
                .last()
                .map_or(text.len(), |(p, _)| p.span.end.offset);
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

    /// Every file that a directory of trees should have: for each name and text, `<name>.cst`
    /// and its content. `parse` gives the tree as the grammar gives it.
    ///
    /// # Errors
    /// If a text does not parse, or [`Self::encode`] fails.
    pub fn files<N: AsRef<str>, T: AsRef<str>>(
        &self,
        texts: impl IntoIterator<Item = (N, T)>,
        parse: &mut dyn FnMut(&str) -> Result<CstNode, String>,
    ) -> Result<Vec<(String, Vec<u8>)>, String> {
        texts
            .into_iter()
            .map(|(name, text)| {
                let (name, text) = (name.as_ref(), text.as_ref());
                let file = parse(text).and_then(|tree| self.encode(text, &tree));
                let file = file.map_err(|e| format!("in the library module {name}: {e}"))?;
                Ok((format!("{name}.cst"), file))
            })
            .collect()
    }
}

/// The texts that [`LibraryTrees::read_or_parse`] parsed in this process.
static PARSED_TEXTS: AtomicUsize = AtomicUsize::new(0);

/// How many texts [`LibraryTrees::read_or_parse`] parsed in this process, for the tests.
#[must_use]
pub fn parsed_texts() -> usize {
    PARSED_TEXTS.load(Ordering::Relaxed)
}

/// The embedded trees of the library of one language.
pub struct LibraryTrees {
    format: TreeFormat,
    files: &'static [(&'static str, &'static [u8])],
}

impl LibraryTrees {
    /// `files` are the names without `.cst` and the contents, in the order of the names, as
    /// `languages/common/trees.rs` writes them for a build script.
    #[must_use]
    pub fn new(grammar: &'static str, files: &'static [(&'static str, &'static [u8])]) -> Self {
        Self {
            format: TreeFormat::new(grammar),
            files,
        }
    }

    #[must_use]
    pub fn format(&self) -> &TreeFormat {
        &self.format
    }

    /// The tree of `text` from the file `name`, as the grammar gives it. Without a file that
    /// holds the tree of `text`, `parse` makes it.
    ///
    /// # Errors
    /// Those of `parse`.
    pub fn read_or_parse(
        &self,
        name: &str,
        text: &str,
        parse: &mut dyn FnMut(&str) -> Result<CstNode, String>,
    ) -> Result<CstNode, String> {
        let file = self.files.binary_search_by(|(n, _)| (*n).cmp(name));
        let tree = file
            .ok()
            .and_then(|i| self.format.decode(self.files[i].1, text));
        tree.map_or_else(
            || {
                PARSED_TEXTS.fetch_add(1, Ordering::Relaxed);
                parse(text)
            },
            Ok,
        )
    }
}

/// Makes the trees below `dir` those of `files`: writes the files that differ, and removes the
/// other `.cst` files.
///
/// # Errors
/// If a file cannot be read, written or removed.
pub fn write_files(dir: &Path, files: &[(String, Vec<u8>)]) -> io::Result<()> {
    let mut written = BTreeSet::new();
    for (name, content) in files {
        let path = dir.join(name);
        if fs::read(&path).ok().as_ref() != Some(content) {
            fs::create_dir_all(path.parent().unwrap_or(dir))?;
            fs::write(&path, content)?;
        }
        written.insert(path);
    }
    remove_others(dir, &written)
}

fn remove_others(dir: &Path, written: &BTreeSet<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            remove_others(&path, written)?;
        } else if path.extension().is_some_and(|e| e == "cst") && !written.contains(&path) {
            fs::remove_file(path)?;
        }
    }
    Ok(())
}

struct Reader<'a> {
    kinds: &'a [&'static str],
    bytes: &'a [u8],
    text: &'a str,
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
                self.text[self.lines[line - 1]..offset].chars().count()
            },
        }
    }

    /// The next node without its children, and the number of them. `before` is the end of the
    /// node before it, or the start of its parent.
    fn node(&mut self, before: usize, parent_end: usize) -> Option<(CstNode, usize)> {
        let kind = *self.kinds.get(self.number()?)?;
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
        let text = self.text.get(start..end)?;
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
