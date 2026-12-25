//! ADR 0214: the instances of GHC's base package.

mod ghc_programs;

use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_options};
use mimoid_lang_common::cli::SourceText;
use std::collections::BTreeSet;
use std::fmt::Write as _;

const PROGRAMS: &str = include_str!("adr0214/programs.txt");
const INSTANCES: &str = include_str!("data/base-instances.tsv");

/// The modules that the names in the list come from. GHC writes a name with its module when
/// two public modules define it differently, so each is also imported qualified.
const MODULES: [&str; 55] = [
    "Control.Applicative",
    "Control.Arrow",
    "Control.Category",
    "Control.Concurrent",
    "Control.Exception",
    "Control.Monad",
    "Control.Monad.Fix",
    "Control.Monad.IO.Class",
    "Control.Monad.ST",
    "Control.Monad.Zip",
    "Data.Array",
    "Data.Array.Byte",
    "Data.Bifoldable",
    "Data.Bifoldable1",
    "Data.Bifunctor",
    "Data.Bitraversable",
    "Data.Bits",
    "Data.Char",
    "Data.Complex",
    "Data.Fixed",
    "Data.Foldable1",
    "Data.Functor.Classes",
    "Data.Functor.Compose",
    "Data.Functor.Const",
    "Data.Functor.Contravariant",
    "Data.Functor.Identity",
    "Data.Functor.Product",
    "Data.Functor.Sum",
    "Data.Int",
    "Data.IORef",
    "Data.Ix",
    "Data.List.NonEmpty",
    "Data.Monoid",
    "Data.Ord",
    "Data.Proxy",
    "Data.Ratio",
    "Data.Semigroup",
    "Data.String",
    "Data.Tuple",
    "Data.Version",
    "Data.Void",
    "Data.Word",
    "Foreign",
    "Foreign.C.ConstPtr",
    "Foreign.C.Types",
    "GHC.Generics",
    "GHC.IsList",
    "Numeric.Natural",
    "System.Exit",
    "System.IO",
    "System.IO.Error",
    "Text.ParserCombinators.ReadP",
    "Text.Printf",
    "Text.Read",
    "Text.Read.Lex",
];

/// Compiles a function for each `have` line that needs its instance. The error names the
/// lines that are wrong.
fn check_list(list: &str) -> Result<(), String> {
    let mut wrong = String::new();
    let mut classes = BTreeSet::new();
    let mut functions = String::new();
    for (at, line) in list.lines().enumerate() {
        if line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let [class, instance, place] = fields[..] else {
            panic!("line {}: {line:?} has not three fields", at + 1);
        };
        let known = place == "have"
            || place.starts_with("excluded ")
            || place
                .strip_prefix("pending ")
                .is_some_and(|n| n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()));
        if !known {
            let _ = writeln!(wrong, "line {}: no place for '{instance}'", at + 1);
        }
        if place != "have" {
            continue;
        }
        classes.insert(class);
        let (context, head) = match instance.rsplit_once("=> ") {
            Some((context, head)) => (format!("{context}=> "), head),
            None => (String::new(), instance),
        };
        let ty = head.split_once(' ').expect("an instance has a type").1;
        let _ = writeln!(
            functions,
            "i{at} :: {context}Q {ty} -> ()\ni{at} = need{class}\n",
            at = at + 1
        );
    }
    if !wrong.is_empty() {
        return Err(wrong);
    }
    let mut source = String::from("module Main where\n\n");
    for m in MODULES {
        let _ = writeln!(source, "import {m}\nimport qualified {m}");
    }
    source.push_str("\ndata Q t = Q\n\nmain :: IO ()\nmain = return ()\n\n");
    for c in classes {
        let _ = writeln!(source, "need{c} :: {c} t => Q t -> ()\nneed{c} _ = ()\n");
    }
    source.push_str(&functions);
    compile_program_with_options(
        &[SourceText::utf8("A.hs", source)],
        &HaskellCompileOptions::default(),
    )
    .map(|_| ())
}

#[test]
fn adr0214_i3_listed_instances_compile() {
    check_list(INSTANCES).unwrap();
}

#[test]
fn adr0214_i3_wrong_lines_fail() {
    let error = check_list("Show\tShow Int\thave\nShow\tShow Bool\t\n").unwrap_err();
    assert!(
        error.contains("line 2: no place for 'Show Bool'"),
        "{error}"
    );
    let error = check_list("Num\tNum Int\thave\nNum\tNum Bool\thave\n").unwrap_err();
    assert!(error.contains("no instance for 'Num Bool'"), "{error}");
    // mimoid must not ask for more than GHC does.
    let error = check_list("Show\tShow (Maybe a)\thave\n").unwrap_err();
    assert!(error.contains("Show"), "{error}");
}

#[test]
fn adr0214_i1_semigroup_and_laziness() {
    ghc_programs::check(PROGRAMS, "semigroup");
}

#[test]
fn adr0214_i1_values_match_ghc() {
    ghc_programs::check(PROGRAMS, "values");
}

/// Only an `IOException` makes `<|>` run the second action.
#[test]
fn adr0214_i2_io_alternative() {
    ghc_programs::check(PROGRAMS, "io");
}

#[test]
fn adr0214_i1_storable_matches_ghc() {
    ghc_programs::check_native("adr0214/storable.hs", include_str!("adr0214/storable.out"));
}
