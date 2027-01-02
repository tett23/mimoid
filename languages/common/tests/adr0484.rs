//! ADR 0484: the format of the syntax trees of a library, with a grammar of words.

#[path = "adr0484/checks.rs"]
mod checks;

use checks::Text;
use mimoid_lang_common::library_tree::{LibraryTrees, parsed_texts, write_files};
use mimoid_lang_common::peghs::{CstNode, Pos, Span};
use std::path::{Path, PathBuf};
use std::{fs, process};

/// The hash and the names of the rules are all that the format takes from it.
const GRAMMAR: &str = "%syntax\nWords <- Word* !.\nWord <- [^ \\n]+\n";

fn node(text: &str, kind: &str, start: usize, end: usize) -> CstNode {
    let pos = |offset: usize| {
        let line_start = text[..offset].rfind('\n').map_or(0, |i| i + 1);
        Pos {
            offset,
            line: text[..offset].matches('\n').count() + 1,
            column: text[line_start..offset].chars().count() + 1,
        }
    };
    CstNode {
        is_token: false,
        kind: kind.to_owned(),
        label: None,
        text: String::new(),
        span: Span {
            start: pos(start),
            end: pos(end),
        },
        children: Vec::new(),
    }
}

/// Parses without libpeghs, which the build may not have.
fn parse(text: &str) -> Result<CstNode, String> {
    let mut root = node(text, "Words", 0, text.len());
    for word in text.split([' ', '\n']).filter(|w| !w.is_empty()) {
        let start = word.as_ptr() as usize - text.as_ptr() as usize;
        let mut token = node(text, "TEXT", start, start + word.len());
        token.is_token = true;
        token.text = word.to_owned();
        let mut rule = node(text, "Word", start, start + word.len());
        rule.label = word.starts_with('あ').then(|| "名札".to_owned());
        rule.children.push(token);
        root.children.push(rule);
    }
    if text.contains('!') {
        return Err("no word has `!`".to_owned());
    }
    Ok(root)
}

fn texts() -> Vec<Text> {
    let many = "x ".repeat(200) + "\n";
    let texts = [
        ("Empty", ""),
        ("a/Two", "あい  b\n"),
        ("a/Lines", "\n b\nあ cc\n\ndd"),
        ("Many", &many),
    ];
    checks::parse_all(texts.into_iter(), parse)
}

/// What a build script embeds after `write_files`.
fn embedded(files: &[(String, Vec<u8>)]) -> LibraryTrees {
    let mut rows: Vec<(&'static str, &'static [u8])> = files
        .iter()
        .map(|(name, file)| {
            let name = name.strip_suffix(".cst").expect("the name of a tree");
            let name: &'static str = Box::leak(name.to_owned().into_boxed_str());
            let file: &'static [u8] = Box::leak(file.clone().into_boxed_slice());
            (name, file)
        })
        .collect();
    rows.sort();
    LibraryTrees::new(GRAMMAR, rows.leak())
}

fn files() -> Vec<(String, Vec<u8>)> {
    let texts = texts();
    LibraryTrees::new(GRAMMAR, &[])
        .format()
        .files(texts.iter().map(|t| (&t.name, &t.text)), &mut parse)
        .expect("the texts should parse")
}

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn adr0484_i1_writing_the_files_leaves_no_others() {
    let dir = Dir(std::env::temp_dir().join(format!("mimoid-adr0484-{}", process::id())));
    let path = |name: &str| dir.0.join(name);
    fs::create_dir_all(path("old/deep")).expect("a directory");
    for (name, content) in [("old/deep/Gone.cst", ""), ("Many.cst", "x"), ("NOTE", "x")] {
        fs::write(path(name), content).expect("a file");
    }
    let files = files();
    assert_eq!(files, self::files(), "the files are the same each time");
    for _ in 0..2 {
        write_files(&dir.0, &files).expect("the files should be written");
        checks::trees_match_the_sources(&embedded(&files), &texts(), &dir.0);
    }
    assert!(!path("old/deep/Gone.cst").exists());
    assert!(path("NOTE").exists());
    let modified = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).expect("a time");
    let before = modified(&path("Many.cst"));
    write_files(&dir.0, &files).expect("the files should be written");
    assert_eq!(modified(&path("Many.cst")), before, "nothing to write");
}

#[test]
fn adr0484_i2_trees_decode_to_what_the_grammar_reads() {
    checks::trees_decode_to_what_the_grammar_reads(&embedded(&files()), &texts());
}

#[test]
fn adr0484_i3_other_files_are_not_used() {
    let texts: Vec<Text> = texts().into_iter().filter(|t| t.name != "Empty").collect();
    checks::other_files_are_not_used(GRAMMAR, &embedded(&files()), &texts, parse);
    // The same text and another grammar.
    let trees = embedded(&files());
    let other = LibraryTrees::new("Words <- Word*\nWord <- .\n", &[]);
    for (text, (_, file)) in self::texts().iter().zip(files()) {
        assert!(trees.format().decode(&file, &text.text).is_some());
        assert!(other.format().decode(&file, &text.text).is_none());
    }
}

#[test]
fn adr0484_i3_errors_of_the_parser_are_returned() {
    let trees = embedded(&files());
    let before = parsed_texts();
    let read = trees.read_or_parse("Many", "a !", &mut parse);
    assert_eq!(read, Err("no word has `!`".to_owned()));
    assert!(parsed_texts() > before);
    let made = trees.format().files([("M", "a !")], &mut parse);
    assert!(made.is_err_and(|e| e == "in the library module M: no word has `!`"));
}

#[test]
fn adr0484_a2_trees_are_small() {
    checks::trees_are_small(&embedded(&files()), &texts());
}
