//! ADR 0471: compiling with proofs that Lean v4.36.0 checks. `scripts/ci/check-mcore-proofs.sh`
//! turns this on.

#[path = "support/adr0471/mod.rs"]
mod support;

use std::fs;
use support::{Dir, OUTPUTS, assert_no_names};

const SPEC: &str = "\
import Mimoid.Spec
open Mimoid
/-- `f` stops with 1. -/
def SecretSpec.One (P : Program) (f : FnName) : Prop :=
  Computes P f (fun args (_ : Unit) => ∃ v, args = [v]) (fun _ r => r = .raw 1)
";

const PROOF: &str = "\
import SecretSpec
import Prog
open Mimoid
theorem SecretProof.one (h : P.Has Prog.program) : SecretSpec.One P Prog.Main__one := by
  intro args _ ⟨v, e⟩; subst e
  exact ⟨_, .mk (h _ _ rfl) rfl .int, rfl⟩
";

#[test]
fn adr0471_i3_checked_program_has_the_same_output() {
    let d = Dir::new("lean");
    fs::write(d.0.join("SecretSpec.lean"), SPEC).unwrap();
    fs::write(d.0.join("SecretProof.lean"), PROOF).unwrap();
    let compile = |out: &str, flags: &[&str]| {
        let _ = fs::remove_file(d.0.join(out));
        d.run(&mut d.compiler(out, flags))
    };
    let mut modes = vec![
        ("full", "proofs: 1 theorem checked\n"),
        ("changed", "proofs: 1 theorem checked (1 from the cache)\n"),
    ];
    for (out, flags) in OUTPUTS {
        let (ok, text) = compile(out, flags);
        assert!(ok, "{text}");
        let plain = fs::read(d.0.join(out)).unwrap();
        for (mode, report) in &modes {
            let proofs = ["--proofs", "proofs.tsv", "--proof-check", mode];
            let (ok, text) = compile(out, &[flags, &proofs].concat());
            assert!(ok && text.ends_with(report), "{out}: {text}");
            let bytes = fs::read(d.0.join(out)).unwrap();
            assert!(plain == bytes, "{out} differs");
            assert_no_names(out, &bytes);
        }
        // One output shows that `full` checks again.
        modes.retain(|(mode, _)| *mode == "changed");
    }

    // A proof that no longer holds leaves no output.
    let wrong = PROOF.replace("rfl⟩", "sorry⟩");
    fs::write(d.0.join("SecretProof.lean"), wrong).unwrap();
    for (out, flags) in &OUTPUTS[..2] {
        let (ok, text) = compile(out, &[flags, &["--proofs", "proofs.tsv"][..]].concat());
        assert!(!ok && text.contains("sorryAx"), "{text}");
        assert!(!d.0.join(out).exists());
    }
}
