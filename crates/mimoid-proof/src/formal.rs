//! Tests of the Lean files in `formal/mcore`: the meaning of mCore, its library, and the tests of
//! both. The examples have programs in Haskell, so `languages/haskell/tests/adr0471_lean.rs`
//! checks those.

use crate::library;
use crate::sources::first_word;
use std::fs;
use std::path::{Path, PathBuf};

/// The words with which a file takes for granted what the kernel does not check, or makes what
/// runs differ from what the logic says.
const FORBIDDEN: [&str; 14] = [
    "sorry",
    "admit",
    "sorryAx",
    "axiom",
    "opaque",
    "native_decide",
    "ofReduceBool",
    "bv_decide",
    "skipKernelTC",
    "csimp",
    "implemented_by",
    "extern",
    "unsafe",
    "partial",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formal/mcore")
}

fn lean_files_below(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            lean_files_below(&path, out);
        } else if path.extension().is_some_and(|e| e == "lean") {
            out.push(path);
        }
    }
}

#[test]
fn adr0471_i2_formal_files_have_no_forbidden_word() {
    let mut files = Vec::new();
    lean_files_below(&root(), &mut files);
    for (module, _) in library::MODULES {
        let file = root().join(crate::sources::file_of(module));
        assert!(files.contains(&file), "{module}");
    }
    for f in files {
        // `nthFn` has no compiled form. An equality that is proved replaces it in what runs.
        let replaces = f.ends_with("Mimoid/Syntax.lean");
        let words = (FORBIDDEN.iter()).filter(|w| !(replaces && **w == "csimp"));
        let text = fs::read_to_string(&f).unwrap();
        assert_eq!(first_word(&text, words), None, "{}", f.display());
    }
}

#[test]
fn adr0471_i2_forbidden_words_are_found() {
    for (bad, want) in [
        ("theorem x : p := by sorry", "sorry"),
        ("axiom x : False", "axiom"),
        ("/- a /- b -/ -- -/ axiom x : False", "axiom"),
        ("theorem x : p := by native_decide", "native_decide"),
        ("@[csimp] theorem x : a = b := c", "csimp"),
        ("partial def f := f", "partial"),
    ] {
        assert_eq!(first_word(bad, FORBIDDEN.iter()), Some(want), "{bad}");
    }
    for good in [
        "-- sorry\n/- axiom -/ def a := 1",
        "def sorry_free := 1",
        "def a := Op.axioms",
    ] {
        assert_eq!(first_word(good, FORBIDDEN.iter()), None, "{good}");
    }
}

#[cfg(feature = "lean-tests")]
mod lean_tests {
    use super::{Path, fs, library, root};
    use crate::export::{ALLOWED_AXIOMS, Terms};
    use crate::lean::{COMMIT, Lean};
    use crate::sources::file_of;

    const MODULES: [&str; 3] = ["Folds", "Library", "Ops"];
    const THEOREMS: [&str; 20] = [
        "Mimoid.Eval.det",
        "Mimoid.Evals.det",
        "Mimoid.Calls.det",
        "Mimoid.Forces.det",
        "Mimoid.evalN_sound",
        "Mimoid.callN_sound",
        "Mimoid.forceN_sound",
        "Mimoid.Eval.not_unsupported",
        "Mimoid.Eval.not_unresolved",
        "Mimoid.Eval.not_meaningless",
        "Mimoid.Computes.partially",
        "Mimoid.IsMap.stops",
        "Mimoid.IsFoldr.stops",
        "Folds.hsum_ok",
        "Folds.total_ok",
        "Folds.keep_ok",
        "Folds.sumUp_ok",
        "Library.abs_ok",
        "Library.twice_ok",
        "Library.half_ok",
    ];

    fn write(dir: &Path, module: &str, text: &str) {
        let file = dir.join(file_of(module));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    /// Lean accepts the files, and con-leche the theorems, which use only the allowed axioms.
    #[test]
    fn adr0471_i2_formal_theorems_are_proved() {
        let lean = Lean::find().unwrap();
        let dir = std::env::temp_dir().join(format!("mimoid-proof-formal-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let dir = dir.canonicalize().unwrap();
        for (module, text) in library::MODULES {
            write(&dir, module, text);
            lean.compile(&dir, module, &[&dir]).unwrap();
        }
        let mut theorems: Vec<String> = THEOREMS.map(str::to_owned).into();
        theorems.push("Library.abs_partially".to_owned());
        for module in MODULES {
            let text = fs::read_to_string(root().join("tests").join(file_of(module))).unwrap();
            write(&dir, module, &text);
            let named = text.lines().filter_map(|l| l.strip_prefix("theorem "));
            let names = named.filter_map(|l| l.split([' ', ':']).next());
            let tests = names.filter(|n| n.starts_with("adr0471_"));
            theorems.extend(tests.map(|n| format!("{module}.{n}")));
        }
        std::thread::scope(|s| {
            for module in MODULES {
                let (lean, dir) = (&lean, &dir);
                s.spawn(move || lean.compile(dir, module, &[dir]).unwrap());
            }
        });
        assert!(theorems.len() > 50, "{theorems:?}");

        write(
            &dir,
            "All",
            "import Mimoid.Run\nimport Folds\nimport Library\nimport Ops\n",
        );
        lean.compile(&dir, "All", &[&dir]).unwrap();
        let file = dir.join("all.ndjson");
        let text = lean.export("All", &theorems, &[&dir], &file).unwrap();
        let mut terms = Terms::new();
        let export = terms.read(&text, COMMIT).unwrap();
        let axioms = terms.axioms_of_theorems(&export, &theorems).unwrap();
        for a in axioms {
            assert!(ALLOWED_AXIOMS.contains(&a.as_str()), "{a}");
        }
        // `leanexport` says nothing about a name that does not exist.
        let missing = ["Mimoid.Eval.no".to_owned()];
        assert!(terms.axioms_of_theorems(&export, &missing).is_err());
        lean.check(&file).unwrap();
        let _ = fs::remove_dir_all(dir);
    }
}
