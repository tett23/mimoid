//! `.mimoid-proofs/`, next to the list of proofs: the theorems and specifications that passed, and
//! the compiled Lean files of mimoid. Nobody commits it.

use crate::export::Form;
use crate::sha256::hex;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use std::{fs, io, process};

pub(crate) const DIR: &str = ".mimoid-proofs";

/// The text of a file about a specification that passed.
const SPEC: &str = "specification\n";

/// Numbers the temporary files of one process.
static NEXT: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Cache {
    dir: PathBuf,
}

impl Cache {
    /// The cache of the lists in `dir`.
    pub(crate) fn of(dir: &Path) -> Self {
        Self { dir: dir.join(DIR) }
    }

    fn file(&self, key: &[u8; 32]) -> PathBuf {
        self.dir.join("passed").join(hex(key))
    }

    /// The form of the statement that passed with `key`.
    pub(crate) fn passed(&self, key: &[u8; 32]) -> Option<Form> {
        match fs::read_to_string(self.file(key)).ok()?.as_str() {
            "total\n" => Some(Form::Total),
            "partial\n" => Some(Form::Partial),
            _ => None,
        }
    }

    /// Writes that a statement passed.
    pub(crate) fn add(&self, key: &[u8; 32], form: Form) -> Result<(), String> {
        self.write(
            key,
            match form {
                Form::Total => "total\n",
                Form::Partial => "partial\n",
            },
        )
    }

    /// Whether a specification passed with `key`.
    pub(crate) fn spec_passed(&self, key: &[u8; 32]) -> bool {
        fs::read_to_string(self.file(key)).is_ok_and(|text| text == SPEC)
    }

    /// Writes that a specification passed.
    pub(crate) fn add_spec(&self, key: &[u8; 32]) -> Result<(), String> {
        self.write(key, SPEC)
    }

    /// Only a whole file ever has the name of a key.
    fn write(&self, key: &[u8; 32], text: &str) -> Result<(), String> {
        let to = self.file(key);
        let from = to.with_extension(unique());
        let write = || {
            fs::create_dir_all(self.dir.join("passed"))?;
            fs::write(&from, text)?;
            fs::rename(&from, &to)
        };
        write().map_err(|e| format!("cannot write {}: {e}", to.display()))
    }

    /// A new directory, which goes away with the result.
    pub(crate) fn work(&self) -> Result<WorkDir, String> {
        let dir = self.dir.join(format!("work.{}", unique()));
        let make = || {
            fs::create_dir_all(&dir)?;
            self.remove_old_work();
            // The cache is not a part of the repository.
            let ignore = self.dir.join(".gitignore");
            if !ignore.exists() {
                fs::write(ignore, "*\n")?;
            }
            fs::canonicalize(&dir)
        };
        make()
            .map(WorkDir)
            .map_err(|e| format!("cannot make {}: {e}", dir.display()))
    }

    /// Removes what a compiler that someone stopped left behind.
    fn remove_old_work(&self) {
        let old = |f: &fs::DirEntry| {
            let age = f
                .metadata()
                .and_then(|m| m.modified())
                .ok()?
                .elapsed()
                .ok()?;
            let name = f.file_name();
            (name.to_str()?.starts_with("work.") && age > Duration::from_secs(86_400)).then_some(())
        };
        let files = fs::read_dir(&self.dir).into_iter().flatten().flatten();
        for f in files.filter(|f| old(f).is_some()) {
            let _ = fs::remove_dir_all(f.path());
        }
    }

    /// The directory `name`, which `fill` fills when it is not there yet.
    pub(crate) fn directory(
        &self,
        name: &str,
        fill: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<PathBuf, String> {
        let to = self.dir.join(name);
        if !to.is_dir() {
            let work = self.work()?;
            let from = work.path().join("new");
            fs::create_dir(&from).map_err(|e| format!("cannot make {}: {e}", from.display()))?;
            fill(&from)?;
            match fs::rename(&from, &to) {
                // Another compiler was faster.
                Err(_) if to.is_dir() => {}
                other => other.map_err(|e| format!("cannot make {}: {e}", to.display()))?,
            }
        }
        to.canonicalize()
            .map_err(|e: io::Error| format!("cannot read {}: {e}", to.display()))
    }
}

fn unique() -> String {
    format!("{}-{}", process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// A directory for the files of one check.
pub(crate) struct WorkDir(PathBuf);

impl WorkDir {
    /// A new directory that does not belong to a cache.
    pub(crate) fn temporary() -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("mimoid-proof-{}", unique()));
        (fs::create_dir(&dir).and_then(|()| fs::canonicalize(&dir)))
            .map(Self)
            .map_err(|e| format!("cannot make {}: {e}", dir.display()))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
