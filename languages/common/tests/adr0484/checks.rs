//! The checks of ADR 0484 that every language with library trees runs on its own library.

use mimoid_lang_common::library_tree::{LibraryTrees, parsed_texts};
use mimoid_lang_common::peghs::CstNode;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

pub type Parse = fn(&str) -> Result<CstNode, String>;

/// A text of the library, with the tree that the grammar gives it.
pub struct Text {
    pub name: String,
    pub text: String,
    pub tree: CstNode,
}

/// Parses each text once, for all tests of an executable, on all cores: the library of OCaml takes
/// more than ten seconds on one.
pub fn parse_all<N: Into<String>, T: Into<String>>(
    texts: impl Iterator<Item = (N, T)>,
    parse: Parse,
) -> Vec<Text> {
    let texts: Vec<(String, String)> = texts.map(|(n, t)| (n.into(), t.into())).collect();
    let (next, workers) = (AtomicUsize::new(0), thread::available_parallelism());
    let work = || {
        let taken = std::iter::from_fn(|| {
            let i = next.fetch_add(1, Ordering::Relaxed);
            texts.get(i).map(|(name, text)| (i, name, text))
        });
        let parsed = taken.map(|(i, name, text)| {
            let tree = parse(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            let (name, text) = (name.clone(), text.clone());
            (i, Text { name, text, tree })
        });
        parsed.collect::<Vec<_>>()
    };
    let mut parsed: Vec<(usize, Text)> = thread::scope(|s| {
        let workers: Vec<_> = (0..workers.map_or(1, usize::from))
            .map(|_| s.spawn(work))
            .collect();
        workers
            .into_iter()
            .flat_map(|w| w.join().expect("the texts should parse"))
            .collect()
    });
    parsed.sort_by_key(|(i, _)| *i);
    parsed.into_iter().map(|(_, text)| text).collect()
}

fn files(trees: &LibraryTrees, texts: &[Text]) -> Vec<(String, Vec<u8>)> {
    let mut parsed = texts.iter().map(|t| t.tree.clone());
    let names = texts.iter().map(|t| (&t.name, &t.text));
    trees
        .format()
        .files(names, &mut |_| Ok(parsed.next().expect("a tree")))
        .expect("the format should hold every tree")
}

/// The `.cst` files below `dir`, by their path below it.
fn committed(dir: &Path, prefix: &str, out: &mut BTreeMap<String, Vec<u8>>) {
    for entry in std::fs::read_dir(dir).expect("a directory of trees") {
        let path = entry.expect("a file").path();
        let name = path.file_name().and_then(|n| n.to_str()).expect("UTF-8");
        if path.is_dir() {
            committed(&path, &format!("{prefix}{name}/"), out);
        } else if name.ends_with(".cst") {
            out.insert(
                format!("{prefix}{name}"),
                std::fs::read(&path).expect("a tree"),
            );
        }
    }
}

/// I1: the files below `dir` are those that the command writes.
pub fn trees_match_the_sources(trees: &LibraryTrees, texts: &[Text], dir: &Path) {
    let made: BTreeMap<_, _> = files(trees, texts).into_iter().collect();
    assert_eq!(made.len(), texts.len(), "two texts have the same name");
    let mut found = BTreeMap::new();
    committed(dir, "", &mut found);
    let names = made.keys().chain(found.keys());
    let mut other: Vec<_> = names.filter(|n| made.get(*n) != found.get(*n)).collect();
    other.sort();
    other.dedup();
    assert!(
        other.is_empty(),
        "{other:?} differ from the library; run `cargo run --example gen_library_trees` in {}",
        dir.parent().unwrap_or(dir).display()
    );
}

/// I2: the embedded trees are used, and are what the grammar gives.
pub fn trees_decode_to_what_the_grammar_reads(trees: &LibraryTrees, texts: &[Text]) {
    assert!(!texts.is_empty());
    for t in texts {
        let read = trees.read_or_parse(&t.name, &t.text, &mut |_| {
            Err("the tree is not used".to_owned())
        });
        assert!(read.as_ref() == Ok(&t.tree), "{}: {:?}", t.name, read.err());
    }
}

/// I3: a file that differs from the one of the text is not used, and the result is the same.
pub fn other_files_are_not_used(
    grammar: &'static str,
    trees: &LibraryTrees,
    texts: &[Text],
    parse: Parse,
) {
    let made = files(trees, texts);
    let smallest = (0..texts.len()).min_by_key(|i| made[*i].1.len());
    let smallest = smallest.expect("a text");
    let (t, file) = (&texts[smallest], &made[smallest].1);
    // Reads `text` with `file` as the only tree, which has the name of `t`.
    let read = |file: &[u8], name: &str, text: &str, tree: &CstNode| {
        let file: &'static [u8] = Box::leak(file.to_vec().into_boxed_slice());
        let name_of_t: &'static str = Box::leak(t.name.clone().into_boxed_str());
        let trees = LibraryTrees::new(grammar, Box::leak(Box::new([(name_of_t, file)])));
        let (mut parsed, before) = (false, parsed_texts());
        let read = trees.read_or_parse(name, text, &mut |given| {
            assert!(given == text);
            parsed = true;
            Ok(tree.clone())
        });
        assert!(read.as_ref() == Ok(tree), "{name}: {:?}", read.err());
        // Other tests count as well, so the number is not exact.
        assert!(!parsed || parsed_texts() > before);
        parsed
    };
    assert!(!read(file, &t.name, &t.text, &t.tree), "the tree is used");
    assert!(read(file, "no such module", &t.text, &t.tree));
    // The format, the writer, libpeghs, the text and the grammar.
    let libpeghs = 6 + usize::from(file[6]);
    for i in [4, 5, libpeghs, libpeghs + 1, libpeghs + 9] {
        let mut other = file.clone();
        other[i] ^= 1;
        assert!(read(&other, &t.name, &t.text, &t.tree), "byte {i}");
    }
    for len in 0..file.len() {
        let short = trees.format().decode(&file[..len], &t.text);
        assert!(short.is_none(), "{len} bytes");
    }
    assert!(read(&[], &t.name, &t.text, &t.tree), "no bytes");
    let short = &file[..file.len() - 1];
    assert!(read(short, &t.name, &t.text, &t.tree), "a byte less");
    let long = [&file[..], &[0]].concat();
    assert!(read(&long, &t.name, &t.text, &t.tree), "a byte more");
    for (other, (_, file)) in texts.iter().zip(&made) {
        if other.name != t.name {
            assert!(read(file, &t.name, &t.text, &t.tree), "{}", other.name);
        }
    }
    let text = format!("{}\n", t.text);
    let tree = parse(&text).expect("the text should parse with a line more");
    assert!(read(file, &t.name, &text, &tree), "a character more");
}

/// A2: the trees are at most five times as large as the texts.
pub fn trees_are_small(trees: &LibraryTrees, texts: &[Text]) {
    let made: usize = files(trees, texts).iter().map(|(_, f)| f.len()).sum();
    let texts: usize = texts.iter().map(|t| t.text.len()).sum();
    assert!(made <= 5 * texts, "{made} bytes for {texts} of text");
}
