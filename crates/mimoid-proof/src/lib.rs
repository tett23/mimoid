//! Checks Lean proofs about the functions of a linked program, before mCore is optimized (root
//! ADR 0471).
//!
//! Nothing here goes into the output. A [`ProofTable`] is not a part of the program, and no mCore
//! expression can hold a [`Proof`].

mod cache;
mod check;
mod export;
#[cfg(test)]
mod formal;
mod json;
mod lean;
mod lean_name;
mod library;
mod list;
mod program;
mod sha256;
mod sources;

pub use list::ProofList;

use check::Plan;
use export::Form;
use mimoid_ir::frontend_ir::FrontendCoreModule;
use std::fmt;
use std::path::PathBuf;

/// Which proofs to check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProofMode {
    /// The ones for which something changed since they passed.
    #[default]
    Changed,
    /// All of them.
    Full,
    /// None of them.
    Off,
}

impl ProofMode {
    /// The mode that `--proof-check` calls `name`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "changed" => Some(Self::Changed),
            "full" => Some(Self::Full),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

/// The result for one line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// The theorem holds. A `partial` one says nothing about whether the function stops.
    Checked {
        partial: bool,
    },
    /// The same as when this passed earlier.
    Cached(Box<Outcome>),
    NotChecked,
}

impl Outcome {
    fn is_partial(&self) -> bool {
        match self {
            Self::Checked { partial } => *partial,
            Self::Cached(earlier) => earlier.is_partial(),
            Self::NotChecked => false,
        }
    }
}

/// The result of a check. Only [`check_proofs`] makes one, and it does not hold the proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    funcs: Vec<String>,
    statement: String,
    outcome: Outcome,
}

impl Proof {
    #[must_use]
    pub fn statement(&self) -> &str {
        &self.statement
    }

    #[must_use]
    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }
}

/// The results for all lines of a list, in its order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofTable {
    proofs: Vec<Proof>,
}

impl ProofTable {
    #[must_use]
    pub fn proofs(&self) -> &[Proof] {
        &self.proofs
    }

    /// The lines to show to the user.
    #[must_use]
    pub fn report(&self) -> String {
        let count_of =
            |f: fn(&Outcome) -> bool| self.proofs.iter().filter(|p| f(&p.outcome)).count();
        let skipped = count_of(|o| *o == Outcome::NotChecked);
        if skipped > 0 {
            let n = count(skipped, "theorem");
            return format!("warning: proofs: {n} not checked (--proof-check off)");
        }
        let cached = match count_of(|o| matches!(o, Outcome::Cached(_))) {
            0 => String::new(),
            n => format!(" ({n} from the cache)"),
        };
        let n = count(self.proofs.len(), "theorem");
        let mut lines = vec![format!("proofs: {n} checked{cached}")];
        lines.extend(self.proofs.iter().filter(|p| p.outcome.is_partial()).map(|p| {
            format!(
                "proofs: {} for {} is partial: it does not show that the function stops, or that \
                 the function uses only expressions with a meaning",
                p.statement,
                p.funcs.join(",")
            )
        }));
        lines.join("\n")
    }
}

fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Why a check failed: at least one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofError {
    messages: Vec<String>,
}

impl ProofError {
    fn new(messages: Vec<String>) -> Self {
        Self { messages }
    }

    fn one(message: String) -> Self {
        Self::new(vec![message])
    }

    fn unless_empty(messages: Vec<String>) -> Result<(), Self> {
        match messages.is_empty() {
            true => Ok(()),
            false => Err(Self::new(messages)),
        }
    }
}

impl fmt::Display for ProofError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.messages.join("\n"))
    }
}

impl std::error::Error for ProofError {}

/// Checks the proofs of `list` against `module`, which is linked and not optimized yet.
pub fn check_proofs(
    module: &FrontendCoreModule,
    list: &ProofList,
    mode: ProofMode,
) -> Result<ProofTable, ProofError> {
    let outcomes: Vec<Outcome> = match mode {
        ProofMode::Off => vec![Outcome::NotChecked; list.len()],
        _ => on_large_stack(|| Plan::new(module, list)?.run(mode))?
            .into_iter()
            .map(|(form, cached)| {
                let checked = Outcome::Checked {
                    partial: form == Form::Partial,
                };
                match cached {
                    true => Outcome::Cached(Box::new(checked)),
                    false => checked,
                }
            })
            .collect(),
    };
    let proofs = (list.proofs.iter().zip(outcomes))
        .map(|(row, outcome)| Proof {
            funcs: row.funcs.clone(),
            statement: row.statement.clone(),
            outcome,
        })
        .collect();
    Ok(ProofTable { proofs })
}

/// The Lean files that a check of `list` reads besides the files of the user, for an editor: the
/// path below the directory to write to, and the text.
pub fn lean_files(
    module: &FrontendCoreModule,
    list: &ProofList,
) -> Result<Vec<(PathBuf, String)>, ProofError> {
    on_large_stack(|| Ok(Plan::new(module, list)?.lean_files()))
}

/// Runs `f` on a thread with the stack that a deep expression needs.
fn on_large_stack<T: Send>(
    f: impl FnOnce() -> Result<T, ProofError> + Send,
) -> Result<T, ProofError> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name("mimoid-proof".to_owned())
            .stack_size(512 * 1024 * 1024)
            .spawn_scoped(scope, f)
            .map_err(|e| ProofError::one(format!("cannot start a thread: {e}")))?
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}
