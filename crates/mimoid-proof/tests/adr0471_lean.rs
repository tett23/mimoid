//! Checks that run Lean v4.36.0. `scripts/ci/check-mcore-proofs.sh` turns them on.

mod support;

use mimoid_ir::frontend_ir::{FrontendCoreModule, FrontendExpr};
use mimoid_proof::{Outcome, ProofMode};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::{fs, io};
use support::{Dir, func, program};

const SPEC: &str = "\
import Mimoid.Spec
import Words
open Mimoid
/-- `f` stops with 1. -/
def Spec.One (P : Program) (f : FnName) : Prop :=
  Computes P f (fun args (_ : Unit) => ∃ v, args = [v]) (fun _ r => r = .raw 1)
/-- The same statement with another name. -/
def Spec.Uno (P : Program) (f : FnName) : Prop := Spec.One P f
/-- If `f` stops, the result is 1. -/
def Spec.MaybeOne (P : Program) (f : FnName) : Prop :=
  PartiallyComputes P f (fun args (_ : Unit) => ∃ v, args = [v]) (fun _ r => r = .raw 1)
/-- A statement in none of the forms. -/
def Spec.Loose (P : Program) (f : FnName) : Prop := ∀ v r, Calls P f [v] r → r = .raw 1
";

/// A file that the statements import.
const WORDS: &str = "def Words.unused := 1\n";

const PROOF: &str = "\
import Spec
import Prog
open Mimoid
theorem Proof.one : Spec.One Prog.program Prog.Main__one := by
  intro args _ ⟨v, h⟩; subst h
  exact ⟨_, .mk rfl rfl .int, rfl⟩
";

/// `Prog` has only the functions that the list reaches, so each of these has its own file.
const TWO_PROOF: &str = "\
import Spec
import Prog
open Mimoid
theorem Two.two : Spec.One Prog.program Prog.Main__two := by
  intro args _ ⟨v, h⟩; subst h
  exact ⟨_, .mk rfl rfl (.app (.cons (.var rfl) .nil) (.mk rfl rfl .int)), rfl⟩
";

const CLOCK_PROOF: &str = "\
import Spec
import Prog
open Mimoid
theorem Clock.clock : Spec.MaybeOne Prog.program Prog.Main__clock := by
  intro args _ r ⟨v, h⟩ c; subst h
  cases c with
  | mk f _ e =>
    have body := congrArg Fn.body (Option.some.inj (show some Prog.f0 = some _ from f))
    rw [← body] at e
    simp only [Prog.f0] at e
    cases e
";

const ONE: &str = "lean\tMain__one\tSpec.One\tProof.one\n";
const TWO: &str = "lean\tMain__two\tSpec.One\tTwo.two\n";

/// A directory with the files above and `list`, in which Lean has already read the library.
fn dir(list: &str) -> Dir {
    static LIBRARY: OnceLock<PathBuf> = OnceLock::new();
    let first = LIBRARY.get_or_init(|| {
        let d = filled(Dir::new(), ONE);
        d.check(&program(), ProofMode::Full).unwrap();
        let to = Path::new(env!("CARGO_TARGET_TMPDIR")).join("library");
        let _ = fs::remove_dir_all(&to);
        copy(&d.0.join(".mimoid-proofs"), &to, "library-").unwrap();
        to
    });
    let d = filled(Dir::new(), list);
    copy(first, &d.0.join(".mimoid-proofs"), "library-").unwrap();
    d
}

fn filled(d: Dir, list: &str) -> Dir {
    d.write("Spec.lean", SPEC).write("Words.lean", WORDS);
    d.write("Proof.lean", PROOF).write("Two.lean", TWO_PROOF);
    d.write("Clock.lean", CLOCK_PROOF).write("proofs.tsv", list);
    d
}

/// Copies what is in `from` and starts with `prefix`.
fn copy(from: &Path, to: &Path, prefix: &str) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for f in fs::read_dir(from)? {
        let f = f?;
        let name = f.file_name();
        if !name.to_str().unwrap().starts_with(prefix) {
            continue;
        }
        match f.path().is_dir() {
            true => copy(&f.path(), &to.join(name), "")?,
            false => fs::copy(f.path(), to.join(name)).map(|_| ())?,
        }
    }
    Ok(())
}

fn total() -> Outcome {
    Outcome::Checked { partial: false }
}

fn cached() -> Outcome {
    Outcome::Cached(Box::new(total()))
}

/// Whether the changed program `m` needs a new check, for each line.
fn checks(d: &Dir, m: &FrontendCoreModule) -> Vec<bool> {
    let table = d.check(m, ProofMode::Changed).unwrap();
    (table.proofs().iter())
        .map(|p| matches!(p.outcome(), Outcome::Checked { .. }))
        .collect()
}

#[test]
fn adr0471_i1_theorem_is_checked_and_then_cached() {
    let d = dir(ONE);
    let table = d.check(&program(), ProofMode::Changed).unwrap();
    assert_eq!(table.proofs()[0].statement(), "Spec.One");
    assert_eq!(table.proofs()[0].outcome(), &total());
    assert_eq!(table.report(), "proofs: 1 theorem checked");
    let again = d.check(&program(), ProofMode::Changed).unwrap();
    assert_eq!(again.proofs()[0].outcome(), &cached());
    assert_eq!(
        again.report(),
        "proofs: 1 theorem checked (1 from the cache)"
    );
    let full = d.check(&program(), ProofMode::Full).unwrap();
    assert_eq!(full.proofs()[0].outcome(), &total());
    let left: Vec<_> = fs::read_dir(d.0.join(".mimoid-proofs"))
        .unwrap()
        .map(|f| f.unwrap().file_name().into_string().unwrap())
        .filter(|f| f.starts_with("work"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

/// One line of the list with a proof of its own file, and what the message must contain.
fn rejected(proof: &str, want: &str) {
    let d = dir("lean\tMain__one\tSpec.One\tBad.one\n");
    d.write("Bad.lean", proof);
    let e = d.check(&program(), ProofMode::Changed).unwrap_err();
    assert!(e.contains(want), "{e}");
    assert!(!d.0.join(".mimoid-proofs/passed").exists());
}

#[test]
fn adr0471_i1_hijacked_statement_is_rejected() {
    rejected(
        "import Spec\nimport Prog\nimport Lean\n\
         macro_rules | `($x:ident) => if x.getId == `Goal.g0 then `(True) else Lean.Macro.throwUnsupported\n\
         theorem Bad.one : True := trivial\n",
        "proofs.tsv:1: Bad.one does not prove Spec.One for Main__one: what Lean checked is not the statement",
    );
}

#[test]
fn adr0471_i1_weaker_statement_is_rejected() {
    rejected("theorem Bad.one : True := trivial\n", "Type mismatch");
}

#[test]
fn adr0471_i2_sorry_is_rejected() {
    rejected(
        "import Spec\nimport Prog\n\
         theorem Bad.one : Spec.One Prog.program Prog.Main__one := by sorry\n",
        "the proof uses the axiom sorryAx",
    );
}

#[test]
fn adr0471_i2_own_axiom_is_rejected() {
    rejected(
        "import Spec\nimport Prog\n\
         axiom cheat : Spec.One Prog.program Prog.Main__one\n\
         theorem Bad.one : Spec.One Prog.program Prog.Main__one := cheat\n",
        "the proof uses the axiom cheat",
    );
}

#[test]
fn adr0471_i2_native_decide_is_rejected() {
    rejected(
        "import Spec\nimport Prog\n\
         def g (n : Nat) : Nat := n * 100\n\
         @[implemented_by g] def f (n : Nat) : Nat := n + 1\n\
         theorem wrong : f 1 = 100 := by native_decide\n\
         theorem boom : False := by have := wrong; simp [f] at this\n\
         theorem Bad.one : Spec.One Prog.program Prog.Main__one := boom.elim\n",
        "the proof uses the axiom wrong._native.native_decide",
    );
}

#[test]
fn adr0471_i12_skipped_kernel_is_rejected() {
    rejected(
        "import Spec\nimport Prog\nimport Lean\nopen Lean Elab\n\
         set_option debug.skipKernelTC true in\n\
         run_elab do\n\
         \x20 addDecl (.thmDecl { name := `hacked, levelParams := [], type := mkConst ``False, value := mkConst ``True.intro })\n\
         theorem Bad.one : Spec.One Prog.program Prog.Main__one := hacked.elim\n",
        "the checker does not accept the proofs: con-leche: invalid: type mismatch in theorem hacked",
    );
}

#[test]
fn adr0471_i1_error_of_lean_names_the_file() {
    rejected(
        "import Spec\nimport Prog\n\ntheorem Bad.one : 1 = 2 := rfl\n",
        "Bad.lean:4: ",
    );
}

#[test]
fn adr0471_i14_other_form_is_rejected() {
    let d = dir("lean\tMain__one\tSpec.Loose\tProof.one\n");
    let e = d.check(&program(), ProofMode::Changed).unwrap_err();
    assert!(
        e.ends_with(
            "proofs.tsv:1: the statement Spec.Loose is none of Computes, ComputesSeq, and \
             PartiallyComputes"
        ),
        "{e}"
    );
}

/// The file of a statement cannot define a form of its own with the name of the real one.
#[test]
fn adr0471_i14_own_form_is_rejected() {
    let d = dir(ONE);
    d.write(
        "Spec.lean",
        "import Mimoid.Syntax\n\
         def Mimoid.Computes (_ : Program) (_ : FnName) : Prop := True\n\
         def Spec.One (P : Mimoid.Program) (f : Mimoid.FnName) : Prop := Mimoid.Computes P f\n",
    );
    d.write(
        "Proof.lean",
        "import Spec\ntheorem Proof.one : True := trivial\n",
    );
    let e = d.check(&program(), ProofMode::Changed).unwrap_err();
    assert!(e.contains("Mimoid.Computes"), "{e}");
}

#[test]
fn adr0471_i14_partial_statement_about_an_effect_is_reported() {
    let d = dir("lean\tMain__clock\tSpec.MaybeOne\tClock.clock\n");
    for from_cache in [false, true] {
        let table = d.check(&program(), ProofMode::Changed).unwrap();
        let report = table.report();
        assert_eq!(report.contains("from the cache"), from_cache);
        assert!(
            report.contains(
                "Spec.MaybeOne for Main__clock is partial: it does not show that the function stops"
            ),
            "{report}"
        );
    }
}

#[test]
fn adr0471_i5_only_what_changed_is_checked_again() {
    let d = dir(&format!("{ONE}{TWO}"));
    let base = program();
    assert_eq!(checks(&d, &base), [true, true]);

    // Names of variables, unrelated functions, and the order of the functions.
    let mut same = base.clone();
    same.funcs[1].params[0] = "y".to_owned();
    if let FrontendExpr::App { args, .. } = &mut same.funcs[1].body {
        args[0] = FrontendExpr::Var("y".to_owned());
    }
    same.funcs[2].body = FrontendExpr::IntLit(7);
    same.funcs.reverse();
    same.funcs
        .insert(0, func("Main__new", &[], FrontendExpr::UnitLit));
    assert_eq!(checks(&d, &same), [false, false]);

    // `two` does not reach what changed in the first case, and `one` does not in the second.
    let mut only_two = base.clone();
    only_two.funcs[1].is_pub = false;
    assert_eq!(checks(&d, &only_two), [false, true]);

    // A constant of a function that both reach: the proofs are wrong now.
    let mut wrong = base.clone();
    wrong.funcs[0].body = FrontendExpr::IntLit(2);
    let e = d.check(&wrong, ProofMode::Changed).unwrap_err();
    assert!(e.contains("Proof.lean:6: "), "{e}");
    // A failure is not in the cache, and the earlier results still are.
    assert!(d.check(&wrong, ProofMode::Changed).is_err());
    assert_eq!(checks(&d, &base), [false, false]);
}

#[test]
fn adr0471_i5_lean_files_and_the_line_change_the_key() {
    let d = dir(ONE);
    let base = program();
    assert_eq!(checks(&d, &base), [true]);

    d.write("Spec.lean", &format!("{SPEC}-- changed\n"));
    assert_eq!(checks(&d, &base), [true], "the statement");
    d.write("Spec.lean", SPEC);
    assert_eq!(checks(&d, &base), [false]);

    d.write("Words.lean", "def Words.unused := 2\n");
    assert_eq!(
        checks(&d, &base),
        [true],
        "a file that the statement imports"
    );
    d.write("Words.lean", WORDS);

    d.write("Proof.lean", &format!("{PROOF}-- changed\n"));
    assert_eq!(checks(&d, &base), [true], "the proof");
    d.write("Proof.lean", PROOF);

    d.write("proofs.tsv", "lean\tMain__one\tSpec.Uno\tProof.one\n");
    assert_eq!(checks(&d, &base), [true], "the name of the statement");
    d.write("proofs.tsv", &format!("# new\n{ONE}"));
    assert_eq!(checks(&d, &base), [false]);
}

#[test]
fn adr0471_i5_broken_cache_entry_is_not_used() {
    let d = dir(ONE);
    assert_eq!(checks(&d, &program()), [true]);
    let passed = d.0.join(".mimoid-proofs/passed");
    for f in fs::read_dir(&passed).unwrap() {
        fs::write(f.unwrap().path(), "").unwrap();
    }
    assert_eq!(checks(&d, &program()), [true]);
}

/// One program with many functions, one of them with a deep body.
#[test]
fn adr0471_i1_large_program_is_written() {
    let mut m = program();
    let deep = (0..600).fold(FrontendExpr::IntLit(1), |body, i| FrontendExpr::Let {
        name: format!("v{i}"),
        value: Box::new(FrontendExpr::IntLit(i)),
        body: Box::new(body),
        purity: None,
    });
    m.funcs.push(func("Main__deep", &[], deep));
    let chain = (0..1000).map(|i| {
        let next = match i {
            999 => "Main__deep".to_owned(),
            i => format!("Main__c{}", i + 1),
        };
        func(&format!("Main__c{i}"), &[], support::app(&next, vec![]))
    });
    m.funcs.extend(chain);
    m.funcs[0].body = FrontendExpr::Let {
        name: "u".to_owned(),
        value: Box::new(FrontendExpr::Closure {
            func: "Main__c0".to_owned(),
            captures: vec![],
        }),
        body: Box::new(FrontendExpr::IntLit(1)),
        purity: None,
    };
    let d = dir("lean\tMain__one\tSpec.One\tBig.one\n");
    d.write(
        "Big.lean",
        "import Spec\nimport Prog\nopen Mimoid\n\
         theorem Big.one : Spec.One Prog.program Prog.Main__one := by\n\
         \x20 intro args _ ⟨v, h⟩; subst h\n\
         \x20 exact ⟨_, .mk rfl rfl (.let_ (.clo .nil) .int), rfl⟩\n",
    );
    d.check(&m, ProofMode::Changed).unwrap();
}
