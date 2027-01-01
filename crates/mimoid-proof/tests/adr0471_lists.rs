//! Lists of proofs whose result does not need Lean.

mod support;

use mimoid_proof::{Outcome, ProofMode};
use support::{Dir, program};

const SPEC: &str = "import Mimoid.Spec\ndef Spec.One := 1\n";
const PROOF: &str = "import Spec\nimport Prog\n";

fn dir(list: &str) -> Dir {
    let dir = Dir::new();
    dir.write("Spec.lean", SPEC).write("Proof.lean", PROOF);
    dir.write("proofs.tsv", list);
    dir
}

#[test]
fn adr0471_i3_empty_list_passes() {
    for mode in [ProofMode::Changed, ProofMode::Full] {
        let table = dir("# nothing\n").check(&program(), mode).unwrap();
        assert!(table.proofs().is_empty());
        assert_eq!(table.report(), "proofs: 0 theorems checked");
    }
}

#[test]
fn adr0471_i16_off_counts_what_it_does_not_check() {
    let d = dir("lean\tMain__one\tSpec.One\tProof.one\nlean\tMain__two\tSpec.One\tProof.two\n");
    let table = d.check(&program(), ProofMode::Off).unwrap();
    assert_eq!(table.proofs()[0].outcome(), &Outcome::NotChecked);
    assert_eq!(
        table.report(),
        "warning: proofs: 2 theorems not checked (--proof-check off)"
    );
    assert!(!d.0.join(".mimoid-proofs").exists());
}

#[test]
fn adr0471_i11_missing_function_is_named() {
    let d = dir("# x\nlean\tMain__one,Main__gone\tSpec.One\tProof.one\n");
    let e = d.check(&program(), ProofMode::Changed).unwrap_err();
    assert_eq!(
        e,
        format!(
            "{}:2: the program has no function 'Main__gone'",
            d.list().display()
        )
    );
}

#[test]
fn adr0471_i1_wrong_files_are_errors() {
    let row = "lean\tMain__one\tSpec.One\tProof.one\n";
    let error = |d: &Dir| d.check(&program(), ProofMode::Changed).unwrap_err();

    let d = dir("lean\tMain__one\tSpec.One\tOther.one\n");
    assert!(error(&d).contains("proofs.tsv:1: no Lean file for 'Other.one'"));

    let d = dir(row);
    d.write("Spec.lean", "import Proof\n");
    d.write("Proof.lean", "import Prog\n");
    assert!(error(&d).contains("the file of a statement imports the file of a proof"));

    d.write("Spec.lean", "import Middle\n")
        .write("Middle.lean", "import Proof\n");
    assert!(error(&d).contains("the file of a statement imports the file of a proof"));

    d.write("Spec.lean", "import Prog\n");
    assert!(error(&d).contains("cannot import Prog"));

    d.write("Spec.lean", "@[implemented_by g] def Spec.One := 1\n");
    assert!(error(&d).contains("a statement cannot use 'implemented_by'"));

    d.write("Spec.lean", SPEC)
        .write("Proof.lean", "import Goal\n");
    assert!(error(&d).contains("cannot import Goal"));

    d.write("Proof.lean", "import A\n")
        .write("A.lean", "import Proof\n");
    assert!(error(&d).contains("the file imports itself"));

    let d = dir("lean\tMain__one\tSpec.One\tSpec.one\n");
    assert!(error(&d).contains("a statement and a proof are in the same file"));

    let d = dir("lean\tMain__one\tMimoid.Computes\tProof.one\n");
    assert!(error(&d).contains("the name Mimoid is taken"));
}
