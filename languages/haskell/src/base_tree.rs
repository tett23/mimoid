//! Syntax trees of the base library, made ahead of time (ADR 0197).
//!
//! `lib/M.cst` holds the tree of the text that CPP makes of `lib/M.hs`, as the grammar gives it:
//! before it is normalized (ADR 0223) and its instances are derived. A module whose text differs
//! with `MIMOID_FFI` (ADR 0184) also has `lib/M.ffi.cst` for that text. The compiler reads the
//! tree instead of parsing the text, as long as everything that the tree depends on is still the
//! same; otherwise it parses the text, which is slower and gives the same result.
//! `cargo run --example gen_base_trees` writes the files.

use crate::extensions::prepare_library;
use crate::lower::{HASKELL_GRAMMAR, parse_tree};
use crate::normalize::normalize_tree;
use crate::program::BASE_LIBRARY;
use mimoid_lang_common::library_tree::TreeFormat;
use mimoid_lang_common::peghs::CstNode;
use std::sync::OnceLock;

/// The files by their path below `lib`, without `.cst`, in order.
const TREES: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/library_trees.rs"));

fn format() -> &'static TreeFormat {
    static FORMAT: OnceLock<TreeFormat> = OnceLock::new();
    FORMAT.get_or_init(|| TreeFormat::new(HASKELL_GRAMMAR))
}

/// The file for the tree `root` of `source`.
///
/// # Errors
/// Those of [`TreeFormat::encode`].
pub fn encode(source: &str, root: &CstNode) -> Result<Vec<u8>, String> {
    format().encode(source, root)
}

/// The tree in `file`, or `None` if the file is not that of `source` as this compiler would
/// write it.
pub fn decode(file: &[u8], source: &str) -> Option<CstNode> {
    format().decode(file, source)
}

/// The path below `lib` of the tree of `module`, without `.cst`.
fn file_stem(module: &str, ffi: bool) -> String {
    let suffix = if ffi { ".ffi" } else { "" };
    format!("{}{suffix}", module.replace('.', "/"))
}

fn embedded(stem: &str) -> Option<&'static [u8]> {
    let i = TREES.binary_search_by(|(n, _)| (*n).cmp(stem)).ok()?;
    Some(TREES[i].1)
}

/// The tree of `text`, which CPP made of the library module `module`, with `MIMOID_FFI` if
/// `ffi`. Without a tree of that text, `parse` makes it.
pub(crate) fn library_tree(
    module: &str,
    ffi: bool,
    text: &str,
    parse: &mut dyn FnMut(&str) -> Result<CstNode, String>,
) -> Result<CstNode, String> {
    let with_ffi = ffi.then(|| embedded(&file_stem(module, true))).flatten();
    match with_ffi.or_else(|| embedded(&file_stem(module, false))) {
        Some(file) => read_or_parse(file, text, parse),
        None => parse(text),
    }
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
    let Some(mut tree) = decode(file, text) else {
        return parse(text);
    };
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
        let plain = prepare_library(source, false).map_err(in_module)?.text;
        let ffi = prepare_library(source, true).map_err(in_module)?.text;
        let texts = [(false, &plain), (true, &ffi)];
        for (is_ffi, text) in &texts[..if plain == ffi { 1 } else { 2 }] {
            let tree = parse_tree(text).map_err(in_module)?;
            let file = encode(text, &tree).map_err(in_module)?;
            out.push((format!("{}.cst", file_stem(module, *is_ffi)), file));
        }
    }
    Ok(out)
}
