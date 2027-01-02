//! Lists of proofs whose result does not need Lean or TLC.

mod support;

use mimoid_proof::{Outcome, ProofMode};
use support::{Dir, LOCK, LOCK_CFG, program};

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

    for (list, want) in [
        ("tla\t-\tA.tla\tA.cfg\n", "1 specification"),
        (
            "tla\t-\tA.tla\tA.cfg\nlean\tf\tS.a\tP.a\ntla\t-\tA.tla\tB.cfg\n",
            "1 theorem and 2 specifications",
        ),
    ] {
        let table = dir(list).check(&program(), ProofMode::Off).unwrap();
        assert_eq!(table.proofs()[0].statement(), "A.tla");
        assert_eq!(
            table.report(),
            format!("warning: proofs: {want} not checked (--proof-check off)")
        );
    }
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

/// Runs `mimoid-proof` in `d`, where it finds only `tlc` in `PATH`.
#[cfg(unix)]
fn run_with_tlc(d: &Dir, tlc: Option<&str>, jar: Option<&str>, args: &[&str]) -> (bool, String) {
    use std::os::unix::fs::PermissionsExt;
    let bin = d.0.join("bin");
    let _ = std::fs::remove_dir_all(&bin);
    std::fs::create_dir(&bin).unwrap();
    if let Some(text) = tlc {
        let file = bin.join("tlc");
        std::fs::write(&file, format!("#!/bin/sh\n{text}\n")).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-proof"));
    cmd.args(args).current_dir(&d.0).env("PATH", &bin);
    match jar {
        Some(jar) => cmd.env("TLA2TOOLS_JAR", jar),
        None => cmd.env_remove("TLA2TOOLS_JAR"),
    };
    let out = cmd.output().unwrap();
    let text = String::from_utf8(out.stderr).unwrap();
    (out.status.success(), text)
}

#[cfg(unix)]
fn lock() -> Dir {
    let d = dir("tla\t-\tLock.tla\tLock.cfg\n");
    d.write("Lock.tla", LOCK).write("Lock.cfg", LOCK_CFG);
    d.write("run.log", "Enter 1\n");
    std::fs::write(d.0.join("a.mcor"), program().to_binary_bytes()).unwrap();
    d
}

#[cfg(unix)]
const CHECK: [&str; 4] = ["check", "a.mcor", "--proofs", "proofs.tsv"];
#[cfg(unix)]
const TRACE: [&str; 5] = ["trace", "Lock.tla", "--config", "Lock.cfg", "run.log"];

#[cfg(unix)]
#[test]
fn adr0471_i9_missing_tlc_is_an_error() {
    let d = lock();
    for (jar, want) in [
        (None, "TLC 2.19 is not installed: there is no tlc in PATH"),
        (Some("no.jar"), "not installed: no.jar is not a file"),
        (Some("bin"), "not installed: bin is not a file"),
        (Some("a.mcor"), "not installed: there is no java in PATH"),
    ] {
        let (ok, text) = run_with_tlc(&d, None, jar, &CHECK);
        let want_all = format!(
            "proofs.tsv: 1 specification not checked: TLC 2.19 is {}",
            &want[want.find("not installed").unwrap()..]
        );
        assert!(!ok && text.contains(&want_all), "{text}");
        let (ok, text) = run_with_tlc(&d, None, jar, &TRACE);
        assert!(!ok && text.contains(want), "{text}");
    }
}

/// Programs in the place of TLC that end early, have another version, or only look right.
#[cfg(unix)]
#[test]
fn adr0471_i9_tlc_that_does_not_finish_is_an_error() {
    let message = |code: u32, text: &str| {
        format!(
            "echo '@!@!@STARTMSG {code}:0 @!@!@'\necho '{text}'\necho '@!@!@ENDMSG {code} @!@!@'\n"
        )
    };
    let banner = message(2262, "TLC2 Version 2.19 of 08 August 2024 (rev: 5a47802)");
    let success = message(2193, "Model checking completed. No error has been found.");
    let counts = message(
        2199,
        "2 states generated, 2 distinct states found, 0 states left on queue.",
    );
    let depth = message(2194, "The depth of the complete state graph search is 2.");
    let good = [&*banner, &success, &counts, &depth].concat();
    let d = lock();
    for (what, text, want) in [
        ("silent", String::new(), "is not TLC 2.19"),
        ("another program", "echo hello".to_owned(), "hello"),
        ("another version", good.replace("2.19", "2.20"), "2.20"),
        ("killed", format!("{good}kill -9 $$"), "did not finish"),
        ("an exit code", format!("{good}exit 1"), "did not finish"),
        ("cut", format!("{banner}{success}"), "did not finish"),
        ("killed early", format!("{banner}kill -9 $$"), "signal: 9"),
    ] {
        for args in [&CHECK[..], &TRACE] {
            let (ok, e) = run_with_tlc(&d, Some(&text), None, args);
            assert!(!ok && e.contains(want), "{what}: {e}");
        }
    }
    assert!(!d.0.join(".mimoid-proofs/passed").exists());
    // The same program without the faults is believed, so the faults are what fails above.
    for args in [&CHECK[..], &TRACE] {
        let (ok, e) = run_with_tlc(&d, Some(&good), None, args);
        assert!(ok, "{e}");
    }
}

#[test]
fn adr0471_a8_wrong_arguments_show_the_usage() {
    for args in [
        &["trace"][..],
        &["trace", "Lock.tla", "run.log"],
        &["trace", "Lock.tla", "--config", "Lock.cfg"],
        &["trace", "Lock.tla", "--proofs", "Lock.cfg", "run.log"],
    ] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-proof"))
            .args(args)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && text.contains("trace <spec.tla>"),
            "{text}"
        );
    }
}
