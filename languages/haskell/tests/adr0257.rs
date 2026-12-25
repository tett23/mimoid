//! ADR 0257: the syntax trees of the base library are those of the text after CPP.

use mimoid::TargetTriple;
use mimoid_hs::base_tree::{decode, encode, library_files, read_or_parse};
use mimoid_hs::cpp::preprocess_with_defines;
use mimoid_hs::extensions::{LibraryForm, pragmas_enable_cpp, prepare_library};
use mimoid_hs::ffi::FFI_CPP_NAME;
use mimoid_hs::lower::parse_module;
use mimoid_hs::program::{BASE_LIBRARY, HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::peghs::{CstNode, Pos, Span};
use std::collections::BTreeSet;
use std::hint::black_box;
use std::path::Path;
use std::time::{Duration, Instant};

fn library_text(source: &str, form: LibraryForm) -> String {
    prepare_library(source, form).expect("CPP").text
}

/// The libraries follow no name that CPP defines for a target, and no name of the caller.
#[test]
fn adr0257_i1_trees_depend_on_the_form_only() {
    for (module, source) in BASE_LIBRARY {
        if !pragmas_enable_cpp(source) {
            continue;
        }
        for form in LibraryForm::WITH_TREES {
            let defines: Vec<_> = form
                .cpp_names()
                .map(|n| (n.to_owned(), "1".to_owned()))
                .collect();
            for target in TargetTriple::all() {
                let text = preprocess_with_defines(source, None, &defines, target).expect("CPP");
                assert!(
                    text == library_text(source, form),
                    "{module} depends on the target"
                );
            }
        }
    }
    let compile = |cpp_defines| {
        let source = SourceText::utf8(
            "Main.hs",
            "import qualified Data.ByteString as B\nmain = print (B.length B.empty)\n",
        );
        let options = HaskellCompileOptions {
            cpp_defines,
            ..HaskellCompileOptions::default()
        };
        compile_program_with_options(&[source], &options)
            .expect("the program should compile")
            .core
    };
    let define = vec![(FFI_CPP_NAME.to_owned(), "1".to_owned())];
    assert!(compile(Vec::new()) == compile(define));
}

#[test]
fn adr0257_i2_a_tree_of_the_other_text_is_not_used() {
    let files = library_files().expect("the library should parse");
    let mut checked = BTreeSet::new();
    for (module, source) in BASE_LIBRARY {
        let file = |form: LibraryForm| {
            let name = format!("{}{}.cst", module.replace('.', "/"), form.suffix());
            &files.iter().find(|(n, _)| *n == name).expect("a tree").1
        };
        let plain = library_text(source, LibraryForm::PLAIN);
        for form in [LibraryForm::FFI, LibraryForm::GENERICS, LibraryForm::STM] {
            let other = library_text(source, form);
            if plain == other {
                continue;
            }
            let plain_file = file(LibraryForm::PLAIN);
            assert!(decode(plain_file, &other).is_none(), "{module}");
            assert!(decode(file(form), &plain).is_none(), "{module}");
            assert!(decode(file(form), &other).is_some(), "{module}");
            checked.insert(form.suffix());
        }
    }
    assert_eq!(checked, BTreeSet::from([".ffi", ".generics", ".stm"]));
}

/// A program can need more than one form at the same time, and then reads a tree of one name.
#[test]
fn adr0257_i4_no_module_looks_at_two_names() {
    for (module, source) in BASE_LIBRARY {
        if !pragmas_enable_cpp(source) {
            continue;
        }
        let texts = LibraryForm::WITH_TREES.map(|f| library_text(source, f));
        let (ffi, generics, stm) = (LibraryForm::FFI, LibraryForm::GENERICS, LibraryForm::STM);
        for form in [
            ffi.with(generics),
            ffi.with(stm),
            generics.with(stm),
            ffi.with(generics).with(stm),
        ] {
            let text = library_text(source, form);
            assert!(texts.contains(&text), "{module}, {form:?}");
        }
    }
}

/// The committed tree that a program reads for the module.
fn committed(module: &str, form: LibraryForm) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("lib")
        .join(module.replace('.', "/"));
    std::fs::read(path.with_extension(format!("{}.cst", form.suffix()).trim_start_matches('.')))
        .or_else(|_| std::fs::read(path.with_extension("cst")))
        .expect("a committed tree")
}

/// `adr0197_i10_trees_match_the_sources` compares every tree as the grammar gives it. This one
/// compares what the compiler goes on with, for a module with infix definitions and for modules
/// with two trees.
#[test]
fn adr0257_i3_reading_a_tree_gives_what_parsing_gives() {
    for module in [
        "Control.Arrow",
        "Data.Binary.Class",
        "Data.ByteString",
        "Foreign.Ptr",
        "GHC.Internal.Conc",
    ] {
        let (_, source) = BASE_LIBRARY
            .iter()
            .find(|(m, _)| *m == module)
            .expect("a module");
        for form in LibraryForm::WITH_TREES {
            let text = library_text(source, form);
            let read = read_or_parse(&committed(module, form), &text, &mut |_| {
                Err("the tree is not used".to_owned())
            });
            let parsed = parse_module(&text).expect("the text should parse");
            assert!(read.expect("a tree") == parsed, "{module}, {form:?}");
        }
    }
}

#[test]
fn adr0257_i4_second_trees_exist_only_where_the_texts_differ() {
    let mut expected = BTreeSet::new();
    for (module, source) in BASE_LIBRARY {
        let path = module.replace('.', "/");
        for form in LibraryForm::WITH_TREES {
            if form == LibraryForm::PLAIN
                || library_text(source, form) != library_text(source, LibraryForm::PLAIN)
            {
                expected.insert(format!("{path}{}.cst", form.suffix()));
            }
        }
    }
    let files = library_files().expect("the library should parse");
    let names: BTreeSet<String> = files.into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, expected);
    assert!(!names.contains("Foreign/C/Types.ffi.cst"));
    assert!(names.contains("GHC/Exts.ffi.cst"));
    assert!(names.contains("Data/Binary/Class.generics.cst"));
}

fn node(text: &str, start: usize, end: usize, children: Vec<CstNode>) -> CstNode {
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
        kind: "Expr".to_owned(),
        label: None,
        text: String::new(),
        span: Span {
            start: pos(start),
            end: pos(end),
        },
        children,
    }
}

fn token(text: &str, start: usize, end: usize) -> CstNode {
    let mut token = node(text, start, end, Vec::new());
    token.is_token = true;
    token.kind = "TEXT".to_owned();
    token.text = text[start..end].to_owned();
    token
}

#[test]
fn adr0257_i5_nodes_of_every_shape_round_trip() {
    let check = |text: &str, tree: CstNode| {
        let file = encode(text, &tree).expect("a tree");
        assert_eq!(decode(&file, text), Some(tree));
    };
    check("", node("", 0, 0, Vec::new()));
    // The number of children, each after a space and one of them across a line.
    for n in [0, 1, 14, 15, 16, 200] {
        let text = " x".repeat(n) + "\n ";
        let children = (0..n).map(|i| token(&text, 2 * i + 1, 2 * i + 2));
        check(&text, node(&text, 0, text.len(), children.collect()));
    }
    // Labels, characters of several bytes, and nodes that do and do not end with their parent.
    let text = "あ\nいう  えお";
    let mut inner = node(text, 4, 10, vec![token(text, 4, 7), token(text, 7, 10)]);
    inner.label = Some("名札".to_owned());
    let mut last = token(text, 12, 18);
    last.label = Some(String::new());
    let tree = node(text, 0, 18, vec![token(text, 0, 3), inner, last]);
    check(text, tree);
    // Deeper than a stack of calls would allow.
    let deep = (0..200_000).fold(token("x", 0, 1), |t, _| node("x", 0, 1, vec![t]));
    let file = encode("x", &deep).expect("a tree");
    let mut read = &decode(&file, "x").expect("a tree");
    let mut depth = 0;
    while let [child] = &read.children[..] {
        read = child;
        depth += 1;
    }
    assert_eq!(depth, 200_000);
    // A node that the format cannot write is an error, not a wrong tree.
    let mut other = token("xy", 0, 1);
    other.text = "y".to_owned();
    assert!(encode("xy", &other).is_err());
    other = token("xy", 0, 1);
    other.kind = "NoSuchRule".to_owned();
    assert!(encode("xy", &other).is_err());
}

/// The record in `docs/benchmarks` has the other half of A1, the growth of `mimoid-hs`.
#[test]
fn adr0257_a1_trees_are_at_most_five_times_the_sources() {
    let (mut trees, mut sources) = (0, 0);
    for (module, source) in BASE_LIBRARY {
        let plain = library_text(source, LibraryForm::PLAIN);
        for form in LibraryForm::WITH_TREES {
            if form == LibraryForm::PLAIN || library_text(source, form) != plain {
                trees += committed(module, form).len();
            }
        }
        sources += source.len();
    }
    assert!(
        trees <= 5 * sources,
        "{trees} bytes for {sources} of source"
    );
}

/// The record in `docs/benchmarks` has the instructions of whole compilations. This compares
/// the part that differs, for the largest modules that such programs load.
#[test]
fn adr0257_a2_reading_the_trees_is_faster_than_parsing() {
    let fastest = |f: &dyn Fn()| -> Duration {
        let time = |_| {
            let start = Instant::now();
            f();
            start.elapsed()
        };
        (0..3).map(time).min().expect("a time")
    };
    for (module, form) in [
        ("Data.Text", LibraryForm::PLAIN),
        ("Foreign.C.Types", LibraryForm::FFI),
    ] {
        let (_, source) = BASE_LIBRARY
            .iter()
            .find(|(m, _)| *m == module)
            .expect("a module");
        let (text, file) = (library_text(source, form), committed(module, form));
        let read = fastest(&|| {
            let tree = read_or_parse(&file, &text, &mut |_| Err("not used".to_owned()));
            black_box(tree.expect("a tree"));
        });
        let parse = fastest(&|| {
            black_box(parse_module(&text).expect("the text should parse"));
        });
        assert!(read < parse, "{module}: {read:?}, parsing takes {parse:?}");
    }
}
