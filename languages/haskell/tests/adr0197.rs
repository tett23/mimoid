//! ADR 0197: the general modules of the base library follow GHC.
//!
//! The expected results are those of GHC 9.10.3.

use mimoid_hs::program::{BASE_LIBRARY, analyze_program, compile_program};
use mimoid_hs::types::{Assoc, FixityKey, fixity_of};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::collections::BTreeMap;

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
        for (home, name) in values.chain(ctors) {
            let key = FixityKey::Global(home.clone(), name.clone());
            let (prec, assoc) = fixity_of(&prog.fixities, &key);
            let keyword = match assoc {
                Assoc::Left => "infixl",
                Assoc::Right => "infixr",
                Assoc::Non => "infix",
            };
            let ours = format!("{keyword} {prec}");
            let theirs = match name.as_str() {
                // Built-in syntax, which no module of GHC exports.
                ":" => "infixr 5",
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
