//! ADR 0471: compiling with specifications that TLC 2.19 checks.
//! `scripts/ci/check-mcore-proofs.sh` turns this on.

#[path = "../support/adr0471/mod.rs"]
mod support;

use std::fs;
use support::{Dir, OUTPUTS, assert_no_names, write_spec};

#[test]
fn adr0471_i3_checked_specification_leaves_the_output_as_it_is() {
    let d = Dir::new("tla");
    write_spec(&d);
    let compile = |out: &str, flags: &[&str]| {
        let _ = fs::remove_file(d.0.join(out));
        d.run(&mut d.compiler(out, flags))
    };
    let proofs = ["--proofs", "proofs.tsv", "--proof-check"];
    for (out, flags) in OUTPUTS {
        let (ok, text) = compile(out, flags);
        assert!(ok, "{text}");
        let plain = fs::read(d.0.join(out)).unwrap();
        let (ok, text) = compile(out, &[flags, &proofs[..2]].concat());
        assert!(ok && text.contains(" within SecretT = {1, 2}\n"), "{text}");
        let bytes = fs::read(d.0.join(out)).unwrap();
        assert!(plain == bytes, "{out} differs");
        assert_no_names(out, &bytes);
    }

    // `full` does not use the result from before.
    let (ok, text) = compile("main", &[&proofs[..], &["full"]].concat());
    assert!(ok, "{text}");
    assert!(
        text.contains("proofs: 0 theorems checked, 1 specification checked within SecretT"),
        "{text}"
    );

    // An invariant that is wrong leaves no output.
    let spec = fs::read_to_string(d.0.join("SecretLock.tla")).unwrap();
    fs::write(d.0.join("SecretLock.tla"), spec.replace("x < 3", "x < 2")).unwrap();
    for (out, flags) in OUTPUTS {
        let (ok, text) = compile(out, &[flags, &proofs[..2]].concat());
        assert!(!ok && text.contains("Invariant Few is violated"), "{text}");
        assert!(!d.0.join(out).exists());
    }
}
