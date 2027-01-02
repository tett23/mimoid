//! ADR 0471: `--proofs` and `--proof-check`, without Lean and TLC. `adr0471_lean.rs` and
//! `lean/adr0471_tla.rs` have the rest.

#[path = "support/adr0471/mod.rs"]
mod support;

use std::fs;
use support::{Dir, OUTPUTS, assert_no_names, write_spec};

/// Compiles to `out` on a machine without Lean: whether it worked, and the messages.
fn compile(d: &Dir, out: &str, flags: &[&str]) -> (bool, String) {
    let none = d.0.join("no-lean");
    d.run(d.compiler(out, flags).env("MIMOID_LEAN_BIN", none))
}

#[test]
fn adr0471_i3_off_warns_and_keeps_the_output() {
    let d = Dir::new("off");
    for (out, flags) in OUTPUTS {
        let (ok, text) = compile(&d, out, flags);
        assert!(ok, "{text}");
        let plain = fs::read(d.0.join(out)).unwrap();
        fs::remove_file(d.0.join(out)).unwrap();
        let proofs = ["--proofs", "proofs.tsv", "--proof-check", "off"];
        let (ok, text) = compile(&d, out, &[flags, &proofs].concat());
        assert!(ok, "{text}");
        assert!(
            text.contains("warning: proofs: 1 theorem not checked (--proof-check off)"),
            "{text}"
        );
        let bytes = fs::read(d.0.join(out)).unwrap();
        assert!(plain == bytes, "{out} differs");
        assert_no_names(out, &bytes);
    }
}

#[test]
fn adr0471_i3_empty_list_keeps_the_output() {
    let d = Dir::new("empty");
    fs::write(d.0.join("proofs.tsv"), "").unwrap();
    assert!(compile(&d, "main.wasm", OUTPUTS[3].1).0);
    let plain = fs::read(d.0.join("main.wasm")).unwrap();
    let (ok, text) = compile(
        &d,
        "main.wasm",
        &[OUTPUTS[3].1, &["--proofs", "proofs.tsv"]].concat(),
    );
    assert!(ok && text.contains("proofs: 0 theorems checked"), "{text}");
    assert!(plain == fs::read(d.0.join("main.wasm")).unwrap());
}

#[test]
fn adr0471_i9_missing_lean_leaves_no_output() {
    let d = Dir::new("no-lean-run");
    for mode in [&[][..], &["--proof-check", "full"]] {
        for (out, flags) in OUTPUTS {
            let (ok, text) = compile(
                &d,
                out,
                &[flags, &["--proofs", "proofs.tsv"], mode].concat(),
            );
            assert!(!ok, "{out}");
            assert!(
                text.contains("1 theorem not checked: Lean v4.36.0 is not installed"),
                "{text}"
            );
            assert!(!d.0.join(out).exists(), "{out}");
        }
    }
}

#[test]
fn adr0471_i9_missing_tlc_leaves_no_output() {
    let d = Dir::new("no-tlc-run");
    write_spec(&d);
    for mode in [&[][..], &["--proof-check", "full"]] {
        for (out, flags) in OUTPUTS {
            let flags = [flags, &["--proofs", "proofs.tsv"], mode].concat();
            let none = d.0.join("no-tlc.jar");
            let (ok, text) = d.run(d.compiler(out, &flags).env("TLA2TOOLS_JAR", none));
            assert!(
                !ok && text.contains("1 specification not checked: TLC 2.19 is not installed"),
                "{out}: {text}"
            );
            assert!(!d.0.join(out).exists(), "{out}");
        }
    }
    let off = ["--proofs", "proofs.tsv", "--proof-check", "off"];
    let (ok, text) = compile(&d, "main", &off);
    assert!(
        ok && text.contains("warning: proofs: 1 specification not checked"),
        "{text}"
    );
}

#[test]
fn adr0471_i11_missing_function_leaves_no_output() {
    let d = Dir::new("missing");
    let list = "lean\tMain__solve\tSecretSpec.One\tSecretProof.one\n";
    fs::write(d.0.join("proofs.tsv"), list).unwrap();
    let (ok, text) = compile(&d, "main", &["--proofs", "proofs.tsv"]);
    assert!(!ok);
    assert!(
        text.contains("proofs.tsv:1: the program has no function 'Main__solve'"),
        "{text}"
    );
    assert!(!d.0.join("main").exists());
}

#[test]
fn adr0471_i16_wrong_flags_are_errors() {
    let d = Dir::new("flags");
    for (flags, want) in [
        (
            &["--proof-check", "full"][..],
            "--proof-check needs --proofs <file>",
        ),
        (
            &["--proof-check", "off"],
            "--proof-check needs --proofs <file>",
        ),
        (&["--proofs"], "missing file after --proofs"),
        (
            &["--proofs", "proofs.tsv", "--proof-check"],
            "missing changed, full, or off",
        ),
        (
            &["--proofs", "proofs.tsv", "--proof-check", "some"],
            "unknown --proof-check 'some'",
        ),
        (&["--proofs", "none.tsv"], "cannot read none.tsv"),
    ] {
        let (ok, text) = compile(&d, "main", flags);
        assert!(!ok && text.contains(want), "{flags:?}: {text}");
        assert!(!d.0.join("main").exists());
    }
}
