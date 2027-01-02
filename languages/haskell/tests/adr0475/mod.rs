//! Root ADR 0475: `formal/HaskellThreads.tla` against `threads.c` and `Conc.hs`, in both directions.
//! `adr0475.rs` has the tests that need no TLC, and `lean/adr0475_tla.rs` the others.

pub mod harness;
pub mod log;
pub mod map;
pub mod mutants;
pub mod paths;
pub mod tlc;
pub mod value;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The text of a file of the repository.
pub fn text(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A directory of its own, which ends with the value. The ones of a `static` stay, and go a day later.
pub struct Dir(PathBuf);

impl Dir {
    pub fn new() -> Self {
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let all = Path::new(env!("CARGO_TARGET_TMPDIR"));
        if seq == 0 {
            remove_old(all);
        }
        let dir = all.join(format!("{PREFIX}{}-{seq}", std::process::id()));
        fs::create_dir_all(&dir).expect("a directory");
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text).expect("write a file");
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const PREFIX: &str = "adr0475-";

fn remove_old(all: &Path) {
    let is_old = |path: &Path| {
        let age = fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()?;
        Some(age > Duration::from_secs(24 * 60 * 60))
    };
    for entry in fs::read_dir(all).into_iter().flatten().flatten() {
        let ours = entry.file_name().to_string_lossy().starts_with(PREFIX);
        if ours && is_old(&entry.path()) == Some(true) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}
