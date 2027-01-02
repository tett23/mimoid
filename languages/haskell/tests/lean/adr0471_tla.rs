//! Root ADR 0471: records of a Haskell program against a specification of its lock.
//! `scripts/ci/check-mcore-proofs.sh` turns this on, for TLC 2.19.

use mimoid_proof::check_trace;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Dir(PathBuf);

impl Dir {
    /// A directory with what `formal/mcore/examples/lock` has.
    fn lock() -> Self {
        let name = format!("adr0471-lock-{}", std::process::id());
        let dir = Self(Path::new(env!("CARGO_TARGET_TMPDIR")).join(name));
        fs::create_dir_all(&dir.0).unwrap();
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formal/mcore/examples/lock");
        for f in ["Lock.tla", "Lock.cfg", "proofs.tsv", "Threads.hs"] {
            fs::copy(from.join(f), dir.0.join(f)).unwrap();
        }
        dir
    }

    /// Compiles `source` with the specification and runs it: the lines that it wrote.
    fn record(&self, source: &str) -> String {
        fs::write(self.0.join("Threads.hs"), source).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
            .current_dir(&self.0)
            .args(["Threads.hs", "-o", "threads", "--proofs", "proofs.tsv"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success() && text.contains("1 specification checked"),
            "{text}"
        );
        let out = Command::new(self.0.join("threads")).output().unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    }

    fn trace(&self, record: &str) -> Result<String, String> {
        let [spec, config, log] = ["Lock.tla", "Lock.cfg", "run.log"].map(|f| self.0.join(f));
        fs::write(&log, record).unwrap();
        check_trace(&spec, &config, &log).map_err(|e| e.to_string())
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn adr0471_a8_record_with_a_lock_passes_and_without_one_fails() {
    let d = Dir::lock();
    let source = fs::read_to_string(d.0.join("Threads.hs")).unwrap();
    let with_lock = d.record(&source);
    let text = d.trace(&with_lock).unwrap();
    assert!(
        text.contains("allows the 4 steps of ") && text.contains(" within T = {1, 2};"),
        "{text}"
    );

    let unsafe_source =
        (source.replace("  takeMVar lock\n", "")).replace("  putMVar lock ()\n", "");
    assert_eq!(unsafe_source.lines().count() + 2, source.lines().count());
    let without_lock = d.record(&unsafe_source);
    // The same actions, in an order that the lock does not allow.
    let sorted = |record: &str| {
        let mut lines: Vec<String> = record.lines().map(str::to_owned).collect();
        lines.sort();
        lines
    };
    assert_eq!(sorted(&without_lock), sorted(&with_lock));
    let e = d.trace(&without_lock).unwrap_err();
    assert!(
        e.contains("run.log:2: ") && e.contains("does not allow this step here"),
        "{without_lock}{e}"
    );

    let e = d.trace("").unwrap_err();
    assert!(e.ends_with("run.log: the record is empty"), "{e}");
}
