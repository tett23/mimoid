//! Root ADR 0471 A4: a proof about a Koka program, whose `int` is exact.
//! `scripts/ci/check-mcore-proofs.sh` turns this on.

use std::fs;
use std::path::Path;
use std::process::Command;

const SOURCE: &str = "\
pub fun away(x : int, y : int) : int
  if x < y then x - y else x + y

pub fun main() : console ()
  println(away(3, 4))
  println(away(9223372036854775807, 1))
";

const SPEC: &str = "\
import Mimoid.Lib
open Mimoid
/-- For all integers, `f` stops with their difference or their sum, without a limit of 64 bits. -/
def AwaySpec.Away (P : Program) (f : FnName) : Prop :=
  Computes P f
    (fun args (n : Int × Int) => args = [.exact n.1, .exact n.2])
    (fun (x, y) r => r = Val.exact (if x < y then x - y else x + y))
";

const PROOF: &str = "\
import AwaySpec
import Prog
open Mimoid
theorem AwayProof.away_ok (h : P.Has Prog.program) : AwaySpec.Away P Prog.away__away := by
  rintro _ ⟨x, y⟩ rfl
  show CallStops _ _ _ _
  mcore_call
  mcore_call <;> mcore_call <;> simp_all
  omega
";

#[test]
fn adr0471_a4_koka_function_is_proved() {
    let dir =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("adr0471-away-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| fs::write(dir.join(name), text).unwrap();
    write("away.kk", SOURCE);
    write("AwaySpec.lean", SPEC);
    write("AwayProof.lean", PROOF);
    write(
        "proofs.tsv",
        "lean\taway__away\tAwaySpec.Away\tAwayProof.away_ok\n",
    );
    let compile = || {
        let out = Command::new(env!("CARGO_BIN_EXE_mimoid-koka"))
            .args(["away.kk", "-o", "away", "--proofs", "proofs.tsv"])
            .current_dir(&dir)
            .output()
            .unwrap();
        (out.status.success(), String::from_utf8(out.stderr).unwrap())
    };
    let (ok, text) = compile();
    assert!(
        ok && text.ends_with("proofs: 1 theorem checked\n"),
        "{text}"
    );
    let out = Command::new(dir.join("away")).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "-1\n9223372036854775808\n"
    );

    write("away.kk", &SOURCE.replace("else x + y", "else x - y"));
    fs::remove_file(dir.join("away")).unwrap();
    let (ok, text) = compile();
    assert!(!ok && text.contains("AwayProof.lean:"), "{text}");
    assert!(!dir.join("away").exists());
    let _ = fs::remove_dir_all(dir);
}
