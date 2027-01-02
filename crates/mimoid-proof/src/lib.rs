//! Checks Lean proofs about the functions of a linked program, before mCore is optimized, and TLA+
//! specifications (root ADR 0471).
//!
//! Nothing here goes into the output. A [`ProofTable`] is not a part of the program, and no mCore
//! expression can hold a [`Proof`].

mod cache;
mod check;
mod config;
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
mod spec;
mod tlc;
mod trace;

pub use list::ProofList;
pub use trace::check_trace;

use check::Plan;
use export::Form;
use mimoid_ir::frontend_ir::FrontendCoreModule;
use std::collections::BTreeMap;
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
    /// TLC found no error in the specification for these constants. This is no proof.
    CheckedWithin {
        constants: String,
    },
    /// The same as when this passed earlier.
    Cached(Box<Outcome>),
    NotChecked,
}

impl Outcome {
    /// The result without where it is from.
    fn result(&self) -> &Self {
        match self {
            Self::Cached(earlier) => earlier.result(),
            other => other,
        }
    }
}

/// What a line of the list names.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    Lean {
        funcs: Vec<String>,
        statement: String,
    },
    Tla {
        spec: String,
        config: String,
    },
}

/// The result of a check. Only [`check_proofs`] makes one, and it does not hold the proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Proof {
    entry: Entry,
    outcome: Outcome,
}

impl Proof {
    /// The name of the statement, or the file of the specification.
    #[must_use]
    pub fn statement(&self) -> &str {
        match &self.entry {
            Entry::Lean { statement, .. } => statement,
            Entry::Tla { spec, .. } => spec,
        }
    }

    #[must_use]
    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    fn is_spec(&self) -> bool {
        matches!(self.entry, Entry::Tla { .. })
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
        let (specs, theorems): (Vec<&Proof>, Vec<&Proof>) =
            self.proofs.iter().partition(|p| p.is_spec());
        if self.proofs.iter().any(|p| p.outcome == Outcome::NotChecked) {
            let counts = [(theorems.len(), "theorem"), (specs.len(), "specification")];
            let counts: Vec<String> = (counts.iter().filter(|(n, _)| *n > 0))
                .map(|(n, what)| count(*n, what))
                .collect();
            let n = counts.join(" and ");
            return format!("warning: proofs: {n} not checked (--proof-check off)");
        }
        let checked = |proofs: &[&Proof], what: &str| {
            let cached = (proofs.iter()).filter(|p| matches!(p.outcome, Outcome::Cached(_)));
            let cached = match cached.count() {
                0 => String::new(),
                n => format!(" ({n} from the cache)"),
            };
            (count(proofs.len(), what), cached)
        };
        let (n, cached) = checked(&theorems, "theorem");
        let mut lines = vec![format!("proofs: {n} checked{cached}")];
        let (n, cached) = checked(&specs, "specification");
        match &specs[..] {
            [] => {}
            [spec] => lines[0] += &format!(", {n} checked{cached} {}", spec.bounds()),
            _ => lines[0] += &format!(", {n} checked{cached} within the constants below"),
        }
        lines.extend(theorems.iter().filter_map(|p| p.partial_note()));
        if specs.len() > 1 {
            lines.extend((specs.iter()).map(|p| format!("proofs: {} {}", p.name(), p.bounds())));
        }
        if !specs.is_empty() {
            lines.push(
                "proofs: a checked specification is no proof: it says nothing about other \
                 constants, or about whether the program follows it"
                    .to_owned(),
            );
        }
        lines.join("\n")
    }
}

impl Proof {
    /// What the line names, for the user.
    fn name(&self) -> String {
        match &self.entry {
            Entry::Lean { funcs, statement } => format!("{statement} for {}", funcs.join(",")),
            Entry::Tla { spec, config } => format!("{spec} with {config}"),
        }
    }

    /// For which constants TLC checked a specification.
    fn bounds(&self) -> String {
        match self.outcome.result() {
            Outcome::CheckedWithin { constants } if !constants.is_empty() => {
                format!("within {constants}")
            }
            _ => "within no constants".to_owned(),
        }
    }

    fn partial_note(&self) -> Option<String> {
        (*self.outcome.result() == Outcome::Checked { partial: true }).then(|| {
            format!(
                "proofs: {} is partial: it does not show that the function stops, or that the \
                 function uses only expressions with a meaning",
                self.name()
            )
        })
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
    let (theorems, specs) = match mode {
        ProofMode::Off => (
            vec![Outcome::NotChecked; list.proofs.len()],
            vec![Outcome::NotChecked; list.specs.len()],
        ),
        _ => std::thread::scope(|scope| {
            let specs = scope.spawn(|| spec::check(list, mode));
            let theorems = check_theorems(module, list, mode);
            let specs = (specs.join()).unwrap_or_else(|panic| std::panic::resume_unwind(panic));
            match (theorems, specs) {
                (Ok(theorems), Ok(specs)) => Ok((theorems, specs)),
                (theorems, specs) => {
                    let errors = [theorems.err(), specs.err()].into_iter().flatten();
                    Err(ProofError::new(errors.flat_map(|e| e.messages).collect()))
                }
            }
        })?,
    };
    let theorems = list.proofs.iter().zip(theorems).map(|(row, outcome)| {
        let entry = Entry::Lean {
            funcs: row.funcs.clone(),
            statement: row.statement.clone(),
        };
        (row.line, Proof { entry, outcome })
    });
    let specs = list.specs.iter().zip(specs).map(|(row, outcome)| {
        let entry = Entry::Tla {
            spec: row.spec.clone(),
            config: row.config.clone(),
        };
        (row.line, Proof { entry, outcome })
    });
    let proofs: BTreeMap<usize, Proof> = theorems.chain(specs).collect();
    Ok(ProofTable {
        proofs: proofs.into_values().collect(),
    })
}

fn check_theorems(
    module: &FrontendCoreModule,
    list: &ProofList,
    mode: ProofMode,
) -> Result<Vec<Outcome>, ProofError> {
    let forms = on_large_stack(|| Plan::new(module, list)?.run(mode))?;
    let outcome = |(form, cached)| {
        let checked = Outcome::Checked {
            partial: form == Form::Partial,
        };
        match cached {
            true => Outcome::Cached(Box::new(checked)),
            false => checked,
        }
    };
    Ok(forms.into_iter().map(outcome).collect())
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
