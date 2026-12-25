//! ADR 0197: the general modules of the base library follow GHC.
//!
//! The expected results are those of GHC 9.10.3.

use mimoid_hs::base_tree::{decode, encode, library_files, read_or_parse};
use mimoid_hs::extensions::{LibraryForm, prepare_library};
use mimoid_hs::lower::{HASKELL_GRAMMAR, HASKELL_TRIVIA, parse_module};
use mimoid_hs::program::{
    BASE_LIBRARY, HaskellCompileOptions, analyze_program,
    compile_base_library_module_with_parser_and_options, compile_program,
    compile_program_with_parser_and_options,
};
use mimoid_hs::types::{Assoc, FixityKey, fixity_of};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::peghs::PeghsGrammar;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The modules of `fixtures/adr0197/fixity`; the entry comes first.
const FIXITY_MODULES: &[(&str, &str)] = &[
    ("Main.hs", include_str!("fixtures/adr0197/fixity/Main.hs")),
    ("A.hs", include_str!("fixtures/adr0197/fixity/A.hs")),
    ("B.hs", include_str!("fixtures/adr0197/fixity/B.hs")),
    ("C.hs", include_str!("fixtures/adr0197/fixity/C.hs")),
    ("D.hs", include_str!("fixtures/adr0197/fixity/D.hs")),
];

#[test]
fn adr0197_i1_fixities_are_per_definition() {
    let expected = "(5,9)
[6,8,3,14]
[9,14,-2,3]
([8,8,6,8],8,[8,6,18,16])
(16,16,16)
6
";
    let mut sources: Vec<SourceText> = FIXITY_MODULES
        .iter()
        .map(|(path, src)| SourceText::utf8(*path, *src))
        .collect();
    let mods = compile_program(&sources).expect("the program should compile");
    assert_e2e_wasm_and_native(&mods, expected);
    sources[1..].reverse();
    let reversed = compile_program(&sources).expect("the program should compile");
    assert_e2e_wasm_and_native(&reversed, expected);
}

/// `fixtures/adr0197/fixities.txt` has the modules that GHC has, and the names whose fixity is
/// not `infixl 9`.
#[test]
fn adr0197_i2_library_fixities_match_ghc() {
    let mut ghc: BTreeMap<&str, BTreeMap<&str, String>> = BTreeMap::new();
    for line in include_str!("fixtures/adr0197/fixities.txt").lines() {
        match line.split_once(' ') {
            None => {
                ghc.entry(line).or_default();
            }
            Some((module, rest)) => {
                let (name, fixity) = rest.split_once(' ').expect("a name and a fixity");
                ghc.entry(module)
                    .or_default()
                    .insert(name, fixity.to_owned());
            }
        }
    }
    let imports: String = BASE_LIBRARY
        .iter()
        .map(|(m, _)| format!("import qualified {m}\n"))
        .collect();
    let main = format!("module Main where\n{imports}main = Prelude.print 1\n");
    let (prog, _) = analyze_program(&[SourceText::utf8("Main.hs", main)])
        .expect("the library should type-check");
    let mut wrong = Vec::new();
    let mut checked = 0;
    for (module, names) in &ghc {
        let iface = &prog.ifaces[*module];
        let values = iface.values.values().map(|v| (&v.module, &v.name));
        let ctors = iface.ctors.values().map(|c| (&c.module, &c.name));
        // The operators of `Data.Ratio`, which `Prelude` declares and a program does not see there.
        let hidden = |name: &str| *module == "Prelude" && ["%", ":%"].contains(&name);
        for (home, name) in values.chain(ctors).filter(|(_, n)| !hidden(n)) {
            let key = FixityKey::Global(home.clone(), name.clone());
            let (prec, assoc) = fixity_of(&prog.fixities, &key);
            let keyword = match assoc {
                Assoc::Left => "infixl",
                Assoc::Right => "infixr",
                Assoc::Non => "infix",
            };
            let ours = format!("{keyword} {prec}");
            let theirs = match name.as_str() {
                // `:` is built-in syntax, which no module of GHC exports, and `:|` is in the Prelude
                // for `sconcat` (ADR 0200).
                ":" | ":|" => "infixr 5",
                n => names.get(n).map_or("infixl 9", String::as_str),
            };
            checked += 1;
            if ours != theirs {
                wrong.push(format!("{module}.{name}: {ours}, GHC has {theirs}"));
            }
        }
    }
    assert!(checked > 1000, "only {checked} names");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn library_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("lib")
}

fn committed_trees(dir: &Path, out: &mut BTreeSet<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("the base library") {
        let path = entry.expect("the base library").path();
        if path.is_dir() {
            committed_trees(&path, out);
        } else if path.extension().is_some_and(|e| e == "cst") {
            out.insert(path);
        }
    }
}

/// The committed trees are those of the sources, and reading one gives what the parser gives.
#[test]
fn adr0197_i10_trees_match_the_sources() {
    let files = library_files().expect("the library should parse");
    let mut committed = BTreeSet::new();
    committed_trees(&library_dir(), &mut committed);
    let expected: BTreeSet<PathBuf> = files.iter().map(|(n, _)| library_dir().join(n)).collect();
    assert_eq!(committed, expected, "run `{GEN}`");
    for (name, content) in &files {
        let file = std::fs::read(library_dir().join(name)).expect("a committed tree");
        assert!(file == *content, "{name} is out of date: run `{GEN}`");
    }
}

#[test]
fn adr0197_i10_trees_decode_to_what_the_grammar_reads() {
    let files = library_files().expect("the library should parse");
    let grammar = PeghsGrammar::load(HASKELL_GRAMMAR, None).expect("the grammar");
    for (module, source) in BASE_LIBRARY {
        let plain = prepare_library(source, LibraryForm::PLAIN)
            .expect("CPP")
            .text;
        for form in LibraryForm::WITH_TREES {
            let text = prepare_library(source, form).expect("CPP").text;
            if form != LibraryForm::PLAIN && text == plain {
                continue;
            }
            let name = |suffix| format!("{}{suffix}.cst", module.replace('.', "/"));
            let file = files
                .iter()
                .find(|(n, _)| *n == name(form.suffix()))
                .or_else(|| files.iter().find(|(n, _)| *n == name("")));
            let (_, file) = file.expect("a tree of the module");
            let tree = decode(file, &text).unwrap_or_else(|| panic!("{module}: no tree"));
            let parsed = grammar
                .parse_cst(&text, HASKELL_TRIVIA)
                .expect("the text should parse");
            assert!(tree == parsed.cst, "{module}: another tree");
        }
    }
}

const GEN: &str = "cargo run --example gen_base_trees";

/// A file that differs anywhere in what its tree depends on, or that ends early, is not used.
#[test]
fn adr0197_i10_other_files_are_not_used() {
    let text = "module M where\nx = \"あ\" + 1\n(f *** g) y = f (g y)\n";
    let tree = parse_module(text).expect("the text should parse");
    let grammar = PeghsGrammar::load(HASKELL_GRAMMAR, None).expect("the grammar");
    let of_grammar = grammar
        .parse_cst(text, HASKELL_TRIVIA)
        .expect("the text should parse")
        .cst;
    // The infix definition is normalized after the tree is read (ADR 0223).
    assert!(of_grammar != tree);
    let file = encode(text, &of_grammar).expect("a tree");
    let parsed = Cell::new(0);
    let read = |file: &[u8], text: &str| {
        let before = parsed.get();
        let t = read_or_parse(file, text, &mut |t| {
            parsed.set(parsed.get() + 1);
            parse_module(t)
        });
        (t.expect("a tree"), parsed.get() > before)
    };
    assert_eq!(read(&file, text), (tree.clone(), false));
    // The format, the writer, libpeghs, the text and the grammar.
    let libpeghs = 6 + usize::from(file[6]);
    for i in [4, 5, libpeghs, libpeghs + 1, libpeghs + 9] {
        let mut other = file.clone();
        other[i] ^= 1;
        assert_eq!(read(&other, text), (tree.clone(), true), "byte {i}");
    }
    for len in 0..file.len() {
        assert_eq!(
            read(&file[..len], text),
            (tree.clone(), true),
            "{len} bytes"
        );
    }
    let mut longer = file.clone();
    longer.push(0);
    assert_eq!(read(&longer, text), (tree, true));
    let edited = "module M where\nx = \"あ\" + 2\n";
    let (t, parsed) = read(&file, edited);
    assert!(parsed && t == parse_module(edited).expect("the text should parse"));
}

/// The parser that a caller gives only gets the sources of the caller and derived instances.
#[test]
fn adr0197_i10_given_parser_does_not_get_library_sources() {
    let library: BTreeSet<String> = BASE_LIBRARY
        .iter()
        .flat_map(|(_, s)| {
            LibraryForm::WITH_TREES.map(|f| prepare_library(s, f).expect("CPP").text)
        })
        .collect();
    let grammar = PeghsGrammar::load(HASKELL_GRAMMAR, None).expect("the grammar");
    let all = Rc::new(Cell::new(0));
    let of_library = Rc::new(Cell::new(0));
    let counts = (all.clone(), of_library.clone());
    let parser = move |_: &str, text: &str| {
        counts.0.set(counts.0.get() + 1);
        if library.contains(text) {
            counts.1.set(counts.1.get() + 1);
        }
        let (rc, cbor) = grammar.parse_raw_cbor_cst_bytes(text.as_bytes())?;
        if rc == 0 {
            Ok(cbor)
        } else {
            Err(format!("rc={rc}"))
        }
    };
    let options = HaskellCompileOptions::default();
    for src in [
        "import qualified Data.Map.Strict as M\nmain = print (M.toList (M.singleton 1 'a'))\n",
        "import Foreign.C.Types\nforeign import ccall \"abs\" c_abs :: CInt -> IO CInt\nmain = c_abs 1 >>= print\n",
        // The forms of three modules at the same time.
        include_str!("ffi/Forms.hs"),
    ] {
        let source = SourceText::utf8("Main.hs", src);
        compile_program_with_parser_and_options(&[source], &options, &parser)
            .expect("the program should compile");
    }
    compile_base_library_module_with_parser_and_options("Data.Text", &options, &parser)
        .expect("the module should compile");
    assert!(all.get() > 0);
    assert_eq!(of_library.get(), 0);
}

fn assert_matches_ghc(name: &str, src: &str, expected: &str) {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)])
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

/// Each line evaluates a function on an argument with an undefined or an infinite part.
#[test]
fn adr0197_i4_laziness() {
    assert_matches_ghc(
        "laziness",
        include_str!("fixtures/adr0197/laziness.hs"),
        include_str!("fixtures/adr0197/laziness.txt"),
    );
}

/// A name that two modules export is not ambiguous.
#[test]
fn adr0197_i5_same_entities() {
    assert_matches_ghc(
        "same entities",
        include_str!("fixtures/adr0197/same_entities.hs"),
        include_str!("fixtures/adr0197/same_entities.txt"),
    );
}

/// `Maybe`, pairs, `Map`, `Set` and types of the program itself, one of them an `Applicative`
/// without a `Monad`.
#[test]
fn adr0197_i9_generalised_functions() {
    assert_matches_ghc(
        "generalised functions",
        include_str!("fixtures/adr0197/generalised.hs"),
        include_str!("fixtures/adr0197/generalised.txt"),
    );
}

/// The rest of a long prefix does not need a stack as deep as the prefix is long.
#[test]
fn adr0197_i4_long_prefixes_do_not_use_the_stack() {
    let program = r#"module Main where
import Data.List

main :: IO ()
main = do
  let n = 100000 :: Int
      xs = [1 .. n]
      row = replicate n 'a'
  print (length (lines (row ++ "\n" ++ row ++ "\nb")), length (words (row ++ " " ++ row)))
  print (snd (span (< n) xs), snd (break (>= n) xs), length (fst (span (< n) xs)))
  print (take 1 (snd (partition (< n) xs)), length (fst (partition even xs)))
  print (map length (group (row ++ "b")), length (snd (splitAt (n - 1) xs)))
"#;
    assert_e2e_wasm_and_native(
        &compile_program(&[SourceText::utf8("Main.hs", program)]).expect("compile"),
        "(3,2)\n([100000],[100000],99999)\n([100000],50000)\n([100000,1],1)\n",
    );
}

/// The instances of the tuples and of `Down`, and the functions on lists.
#[test]
fn adr0197_a1_tuples_and_names() {
    assert_matches_ghc(
        "tuples_and_names",
        include_str!("fixtures/adr0197/tuples_and_names.hs"),
        include_str!("fixtures/adr0197/tuples_and_names.txt"),
    );
}

/// Functions and tuples as functors, and the instances of `Solo`, `Identity`, `Const` and `Down`.
#[test]
fn adr0197_a1_wrappers() {
    assert_matches_ghc(
        "wrappers",
        include_str!("fixtures/adr0197/wrappers.hs"),
        include_str!("fixtures/adr0197/wrappers.txt"),
    );
}

/// The wrappers of `Data.Monoid` and `Data.Semigroup`, and the classes of types of two arguments.
#[test]
fn adr0197_a1_monoids() {
    assert_matches_ghc(
        "monoids",
        include_str!("fixtures/adr0197/monoids.hs"),
        include_str!("fixtures/adr0197/monoids.txt"),
    );
}

/// Fixed points, zips, the lifted classes, and compositions, products and sums of functors.
#[test]
fn adr0197_a1_functors() {
    assert_matches_ghc(
        "functors",
        include_str!("fixtures/adr0197/functors.hs"),
        include_str!("fixtures/adr0197/functors.txt"),
    );
}

/// The functions of `Numeric` on integers.
#[test]
fn adr0197_a1_numeric() {
    assert_matches_ghc(
        "numeric",
        include_str!("fixtures/adr0197/numeric.hs"),
        include_str!("fixtures/adr0197/numeric.txt"),
    );
}

/// Each line has one number for the answers of a function for all the characters.
#[test]
fn adr0197_i6_every_character() {
    assert_matches_ghc(
        "every_character",
        include_str!("fixtures/adr0197/every_character.hs"),
        include_str!("fixtures/adr0197/every_character.txt"),
    );
}

/// The text of characters and strings, and `lexLitChar` and `readLitChar`.
#[test]
fn adr0197_i7_shown_characters() {
    assert_matches_ghc(
        "shown_characters",
        include_str!("fixtures/adr0197/shown_characters.hs"),
        include_str!("fixtures/adr0197/shown_characters.txt"),
    );
}

/// Only a program that reaches a function of `Data.Char` contains the Unicode tables.
#[test]
fn adr0197_i8_no_table_without_data_char() {
    let has_table = |body: &str| {
        let src = format!("module Main where\nimport Data.Char\nmain :: IO ()\nmain = {body}\n");
        compile_program(&[SourceText::utf8("Main.hs", &src)])
            .expect("compile")
            .iter()
            .flat_map(|m| &m.funcs)
            .any(|f| f.name.starts_with("GHC__Unicode__Tables__"))
    };
    assert!(!has_table("print 1"));
    assert!(!has_table("print (words \"a b\", isSpace 'a')"));
    assert!(has_table("print (isAlpha 'a')"));
}
