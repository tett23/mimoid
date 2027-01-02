//! One check of a list of proofs.

use crate::cache::Cache;
use crate::export::{ALLOWED_AXIOMS, FORMAT, Form, Given, Terms};
use crate::lean::{COMMIT, Lean, VERSION};
use crate::list::{ProofList, Row};
use crate::program::Program;
use crate::sha256::{Fields, hex, sha256};
use crate::sources::{Sources, file_of};
use crate::{ProofError, ProofMode, lean_name, library};
use mimoid_ir::frontend_ir::FrontendCoreModule;
use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

/// The source of this crate: a cache from before a change of it has no use.
pub(crate) const OWN_SOURCE: &[(&str, &str)] = &[
    ("cache.rs", include_str!("cache.rs")),
    ("check.rs", include_str!("check.rs")),
    ("config.rs", include_str!("config.rs")),
    ("export.rs", include_str!("export.rs")),
    ("json.rs", include_str!("json.rs")),
    ("lean.rs", include_str!("lean.rs")),
    ("lean_name.rs", include_str!("lean_name.rs")),
    ("lib.rs", include_str!("lib.rs")),
    ("library.rs", include_str!("library.rs")),
    ("list.rs", include_str!("list.rs")),
    ("program.rs", include_str!("program.rs")),
    ("sha256.rs", include_str!("sha256.rs")),
    ("sources.rs", include_str!("sources.rs")),
    ("spec.rs", include_str!("spec.rs")),
    ("tlc.rs", include_str!("tlc.rs")),
];

/// What the keys of all theorems contain.
struct Common<'a> {
    own: &'a [(&'a str, &'a str)],
    library: &'a [(&'a str, &'a str)],
    versions: &'a [&'a str],
    axioms: &'a [&'a str],
}

impl Common<'_> {
    const CURRENT: Common<'static> = Common {
        own: OWN_SOURCE,
        library: library::MODULES,
        // `con-leche` comes with Lean and has no version of its own.
        versions: &[env!("CARGO_PKG_VERSION"), VERSION, COMMIT, FORMAT],
        axioms: &ALLOWED_AXIOMS,
    };

    fn key(&self) -> [u8; 32] {
        let mut key = Fields::default();
        for files in [self.own, self.library] {
            key.count(files.len());
            for (name, text) in files {
                key.add(name).add(text);
            }
        }
        for list in [self.versions, self.axioms] {
            key.count(list.len());
            for x in list {
                key.add(x);
            }
        }
        key.sha256()
    }
}

/// A line of the list with everything that its check needs.
struct Theorem<'l> {
    row: &'l Row,
    /// The numbers of its functions in `Prog`.
    funcs: Vec<usize>,
    /// The proposition and the proof as Lean terms.
    goal: String,
    proof: String,
    statement_module: String,
    proof_module: String,
}

/// A list of proofs with the functions and the Lean files that it names.
pub(crate) struct Plan<'l, 'm> {
    list: &'l ProofList,
    program: Program<'m>,
    sources: Sources,
    theorems: Vec<Theorem<'l>>,
}

impl<'l, 'm> Plan<'l, 'm> {
    pub(crate) fn new(
        module: &'m FrontendCoreModule,
        list: &'l ProofList,
    ) -> Result<Self, ProofError> {
        let mut plan = Self {
            list,
            program: Program::new(module),
            sources: Sources::new(list.dir()),
            theorems: Vec::new(),
        };
        let mut errors = Vec::new();
        for row in &list.proofs {
            match plan.theorem(row) {
                Ok(t) => plan.theorems.push(t),
                Err(es) => errors.extend(es.iter().map(|e| list.at(row.line, e))),
            }
        }
        ProofError::unless_empty(errors)?;
        let proofs: BTreeSet<String> = (plan.theorems.iter())
            .map(|t| t.proof_module.clone())
            .collect();
        let errors: Vec<String> = (plan.theorems.iter())
            .filter_map(|t| {
                let statement = plan.sources.check_statement(&t.statement_module, &proofs);
                let proof = || {
                    plan.sources
                        .order(&BTreeSet::from([t.proof_module.clone()]))
                };
                let e = statement.err().or_else(|| proof().err())?;
                Some(list.at(t.row.line, &e))
            })
            .collect();
        ProofError::unless_empty(errors)?;
        plan.program.write();
        Ok(plan)
    }

    fn theorem(&mut self, row: &'l Row) -> Result<Theorem<'l>, Vec<String>> {
        let mut errors = Vec::new();
        let mut funcs = Vec::new();
        let mut goal = vec![absolute(&row.statement), "P".to_owned()];
        for f in &row.funcs {
            match (self.program.number(f), lean_name::of_func(f)) {
                (None, _) => errors.push(format!("the program has no function '{f}'")),
                (_, None) => errors.push(format!("'{f}' cannot be a name in the Lean module Prog")),
                (Some(n), Some(name)) => {
                    funcs.push(n);
                    goal.push(format!("Prog.{name}"));
                }
            }
        }
        let mut module = |name: &str| {
            let module = self.sources.module_of(name)?;
            self.sources.read(&module)?;
            Ok(module)
        };
        match (module(&row.statement), module(&row.proof)) {
            (Ok(statement_module), Ok(proof_module)) if errors.is_empty() => Ok(Theorem {
                row,
                funcs,
                goal: format!(
                    "∀ P : Mimoid.Program, Mimoid.Program.Has P Prog.program → {}",
                    goal.join(" ")
                ),
                // `@`, because the proof can take the program as an implicit argument.
                proof: format!("@{}", absolute(&row.proof)),
                statement_module,
                proof_module,
            }),
            (a, b) => {
                errors.extend(
                    [a, b]
                        .into_iter()
                        .filter_map(|r: Result<String, String>| r.err()),
                );
                errors.dedup();
                Err(errors)
            }
        }
    }

    /// The keys of the theorems: the SHA-256 of everything that the result of a check depends on.
    fn keys(&self, common: &Common<'_>) -> Result<Vec<[u8; 32]>, ProofError> {
        let common = common.key();
        let mut files: HashMap<(&str, &str), [u8; 32]> = HashMap::new();
        let mut texts: HashMap<&str, [u8; 32]> = HashMap::new();
        let mut keys = Vec::with_capacity(self.theorems.len());
        for t in &self.theorems {
            let mut key = Fields::default();
            key.add("mimoid-proof").add(common);
            key.add("lean").count(t.row.funcs.len());
            for f in &t.row.funcs {
                key.add(f);
            }
            key.add(&t.row.statement).add(&t.row.proof);
            key.add(&t.goal).add(&t.proof);
            let modules = (t.statement_module.as_str(), t.proof_module.as_str());
            let hash = match files.entry(modules) {
                Entry::Occupied(known) => *known.get(),
                Entry::Vacant(new) => {
                    let roots = BTreeSet::from([modules.0.to_owned(), modules.1.to_owned()]);
                    let mut hash = Fields::default();
                    for m in self.sources.order(&roots).map_err(ProofError::one)? {
                        let text = (texts.entry(m))
                            .or_insert_with(|| sha256(self.sources.get(m).text.as_bytes()));
                        hash.add(m).add(text);
                    }
                    *new.insert(hash.sha256())
                }
            };
            key.add(hash);
            // The numbers as well: a statement can say something about them.
            for (n, f) in self.program.reached(&t.funcs) {
                key.count(n).add(f.name).add(f.key);
            }
            keys.push(key.sha256());
        }
        Ok(keys)
    }

    /// The form of each theorem, and whether its result is from the cache.
    pub(crate) fn run(&self, mode: ProofMode) -> Result<Vec<(Form, bool)>, ProofError> {
        let cache = Cache::of(self.list.dir());
        let keys = self.keys(&Common::CURRENT)?;
        let known: Vec<Option<Form>> = (keys.iter())
            .map(|k| cache.passed(k).filter(|_| mode == ProofMode::Changed))
            .collect();
        let todo: Vec<&Theorem<'_>> = (self.theorems.iter().zip(&known))
            .filter(|(_, k)| k.is_none())
            .map(|(t, _)| t)
            .collect();
        let mut checked = match todo.is_empty() {
            true => Vec::new(),
            false => self.check(&todo, &cache)?,
        }
        .into_iter();
        (known.iter().zip(&keys))
            .map(|(known, key)| match known {
                Some(form) => Ok((*form, true)),
                None => {
                    let form = checked.next().expect("a form for each theorem");
                    cache.add(key, form).map_err(ProofError::one)?;
                    Ok((form, false))
                }
            })
            .collect()
    }

    fn statement_modules(theorems: &[&Theorem<'_>]) -> BTreeSet<String> {
        (theorems.iter().map(|t| t.statement_module.clone())).collect()
    }

    fn proof_modules(theorems: &[&Theorem<'_>]) -> BTreeSet<String> {
        (theorems.iter().map(|t| t.proof_module.clone())).collect()
    }

    /// Lean's module `Goal`: the propositions, without anything from the proofs.
    fn goal_lean(theorems: &[&Theorem<'_>]) -> String {
        // The module with the forms is here so that no file of the user can define them.
        let modules = Self::statement_modules(theorems);
        let heads = [library::SPEC_MODULE, "Prog"].into_iter();
        heads
            .chain(modules.iter().map(String::as_str))
            .map(|m| format!("import {m}\n"))
            .chain(
                (theorems.iter().enumerate())
                    .map(|(i, t)| format!("def Goal.g{i} : Prop := {}\n", t.goal)),
            )
            .collect()
    }

    fn check_lean(theorems: &[&Theorem<'_>]) -> String {
        let modules = Self::proof_modules(theorems);
        (["Goal"]
            .into_iter()
            .chain(modules.iter().map(String::as_str)))
        .map(|m| format!("import {m}\n"))
        .chain(
            (theorems.iter().enumerate())
                .map(|(i, t)| format!("theorem Check.c{i} : Goal.g{i} := {}\n", t.proof)),
        )
        .collect()
    }

    /// The files of `mimoid-proof export`.
    pub(crate) fn lean_files(&self) -> Vec<(PathBuf, String)> {
        let theorems: Vec<&Theorem<'_>> = self.theorems.iter().collect();
        let own = [
            (file_of("Prog"), self.program.lean()),
            (file_of("Goal"), Self::goal_lean(&theorems)),
            (file_of("Check"), Self::check_lean(&theorems)),
        ];
        (library::MODULES.iter())
            .map(|(m, text)| (file_of(m), (*text).to_owned()))
            .chain(own)
            .collect()
    }

    /// An error about one theorem.
    fn about(&self, t: &Theorem<'_>, what: &str) -> String {
        let Row {
            line,
            funcs,
            statement,
            proof,
        } = t.row;
        let funcs = funcs.join(",");
        let what = format!("{proof} does not prove {statement} for {funcs}: {what}");
        self.list.at(*line, &what)
    }

    /// Runs Lean and the checker for `theorems`.
    fn check(&self, theorems: &[&Theorem<'_>], cache: &Cache) -> Result<Vec<Form>, ProofError> {
        let lean = Lean::find().map_err(|e| {
            let n = crate::count(theorems.len(), "theorem");
            let path = self.list.path.display();
            ProofError::one(format!("{path}: {n} not checked: {e}"))
        })?;
        let library = compiled_library(&lean, cache).map_err(ProofError::one)?;
        let work = cache.work().map_err(ProofError::one)?;
        let [base, proofs] = ["base", "proofs"].map(|d| work.path().join(d));
        let roots: [&Path; 3] = [&library, &base, &proofs];

        // First everything about the statements. Lean has not read a proof yet.
        let statement_files =
            (self.sources.order(&Self::statement_modules(theorems))).map_err(ProofError::one)?;
        let (program, statements) = std::thread::scope(|s| {
            let program = s.spawn(|| {
                let text = self.program.lean();
                write(&base, "Prog", &text)?;
                (lean.compile(&base, "Prog", &roots[..1]))
                    .map_err(|e| format!("internal error: Prog.lean: {}", first(e)))
            });
            let statements = self.compile_user_files(&lean, &base, &statement_files, &roots[..2]);
            (program.join().expect("no panic"), statements)
        });
        statements.and(program).map_err(ProofError::one)?;
        self.compile_rows(
            &lean,
            &base,
            "Goal",
            Self::goal_lean(theorems),
            theorems,
            &roots[..2],
        )?;
        let ids = |kind: &str| -> Vec<String> {
            (0..theorems.len()).map(|i| format!("{kind}{i}")).collect()
        };
        let mut terms = Terms::new();
        let goals = (lean.export(
            "Goal",
            &ids("Goal.g"),
            &roots[..2],
            &base.join("goal.ndjson"),
        ))
        .and_then(|text| terms.read(&text, COMMIT))
        .map_err(ProofError::one)?;
        let forms = [
            (terms.name(&["Mimoid", "Computes"]), Form::Total),
            (terms.name(&["Mimoid", "ComputesSeq"]), Form::Total),
            (terms.name(&["Mimoid", "PartiallyComputes"]), Form::Partial),
        ];
        let names: Vec<(u32, u32)> = (0..theorems.len())
            .map(|i| {
                let goal = terms.name(&["Goal", &format!("g{i}")]);
                (goal, terms.name(&["Check", &format!("c{i}")]))
            })
            .collect();
        let given = Given {
            program: terms.name(&["Mimoid", "Program"]),
            has: terms.name(&["Mimoid", "Program", "Has"]),
            written: terms.name(&["Prog", "program"]),
        };
        let found: Vec<Option<Option<Form>>> = (names.iter())
            .map(|(goal, _)| {
                let statement = terms.for_all_programs(&goals, *goal, given)?;
                Some(terms.form(&goals, statement, &forms))
            })
            .collect();
        let errors = (found.iter().zip(theorems).filter(|(f, _)| f.is_none())).map(|(_, t)| {
            let what = format!(
                "a file of the statement {} changes how Lean reads the goal",
                t.row.statement
            );
            self.list.at(t.row.line, &what)
        });
        ProofError::unless_empty(errors.collect())?;
        let found: Vec<Option<Form>> = found.into_iter().flatten().collect();
        let errors = (found.iter().zip(theorems).filter(|(f, _)| f.is_none())).map(|(_, t)| {
            let what = format!(
                "the statement {} is none of Computes, ComputesSeq, and PartiallyComputes",
                t.row.statement
            );
            self.list.at(t.row.line, &what)
        });
        ProofError::unless_empty(errors.collect())?;

        // Then the proofs.
        let proof_files =
            (self.sources.order(&Self::proof_modules(theorems))).map_err(ProofError::one)?;
        let new: Vec<&str> = (proof_files.into_iter())
            .filter(|m| !statement_files.contains(m))
            .collect();
        (self.compile_user_files(&lean, &proofs, &new, &roots)).map_err(ProofError::one)?;
        self.compile_rows(
            &lean,
            &proofs,
            "Check",
            Self::check_lean(theorems),
            theorems,
            &roots,
        )?;
        let file = proofs.join("check.ndjson");
        let checks = (lean.export("Check", &ids("Check.c"), &roots, &file))
            .and_then(|text| terms.read(&text, COMMIT))
            .map_err(ProofError::one)?;
        let mistakes = terms.mistakes(&goals, &checks, &names);
        ProofError::unless_empty(
            (mistakes.into_iter())
                .map(|(i, what)| match i {
                    Some(i) => self.about(theorems[i], &what),
                    None => format!("{}: {what}", self.list.path.display()),
                })
                .collect(),
        )?;
        lean.check(&file)
            .map_err(|e| ProofError::one(format!("{}: {e}", self.list.path.display())))?;
        Ok(found.into_iter().flatten().collect())
    }

    /// Copies the files of the user for `modules` to `root`, and compiles them in this order.
    fn compile_user_files(
        &self,
        lean: &Lean,
        root: &Path,
        modules: &[&str],
        roots: &[&Path],
    ) -> Result<(), String> {
        // All files are there before Lean runs the first one.
        for m in modules {
            write(root, m, &self.sources.get(m).text)?;
        }
        modules.iter().try_for_each(|m| {
            lean.compile(root, m, roots).map_err(|errors| {
                let path = self.sources.get(m).path.display().to_string();
                let lines = errors.iter().map(|(line, e)| match line {
                    Some(n) => format!("{path}:{n}: {e}"),
                    None => format!("{path}: {e}"),
                });
                lines.take(10).collect::<Vec<_>>().join("\n")
            })
        })
    }

    /// Writes and compiles a module that ends with a line for each of `theorems`.
    fn compile_rows(
        &self,
        lean: &Lean,
        root: &Path,
        module: &str,
        text: String,
        theorems: &[&Theorem<'_>],
        roots: &[&Path],
    ) -> Result<(), ProofError> {
        write(root, module, &text).map_err(ProofError::one)?;
        let head = text.lines().count() - theorems.len();
        lean.compile(root, module, roots).map_err(|errors| {
            let message = |(line, e): (Option<i64>, String)| {
                let row = line
                    .and_then(|n| usize::try_from(n).ok()?.checked_sub(head + 1))
                    .and_then(|i| theorems.get(i));
                match row {
                    Some(t) => self.about(t, &e),
                    None => format!("{}: {module}.lean: {e}", self.list.path.display()),
                }
            };
            ProofError::new(errors.into_iter().map(message).collect())
        })
    }
}

fn absolute(name: &str) -> String {
    let parts = lean_name::parse(name).unwrap_or_default();
    lean_name::absolute(&parts).unwrap_or_default()
}

fn first(errors: Vec<(Option<i64>, String)>) -> String {
    errors
        .into_iter()
        .next()
        .map_or_else(String::new, |(line, e)| {
            format!("line {}: {e}", line.unwrap_or_default())
        })
}

fn write(root: &Path, module: &str, text: &str) -> Result<(), String> {
    let path = root.join(file_of(module));
    (path.parent().map_or(Ok(()), fs::create_dir_all))
        .and_then(|()| fs::write(&path, text))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The directory with the compiled Lean files of mimoid.
fn compiled_library(lean: &Lean, cache: &Cache) -> Result<PathBuf, String> {
    let mut key = Fields::default();
    key.add(COMMIT);
    for (name, text) in library::MODULES {
        key.add(name).add(text);
    }
    let name = format!("library-{}", &hex(&key.sha256())[..32]);
    cache.directory(&name, |dir| {
        for (name, text) in library::MODULES {
            write(dir, name, text)?;
        }
        library::MODULES.iter().try_for_each(|(name, _)| {
            (lean.compile(dir, name, &[dir]))
                .map_err(|e| format!("internal error: {name}: {}", first(e)))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mimoid_ir::builtins::ValType;
    use mimoid_ir::frontend_ir::{FrontendExpr, FrontendFunc, InlineHint};

    #[test]
    fn adr0471_i5_own_source_is_whole() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .filter(|f| !["main.rs", "formal.rs", "trace.rs"].contains(&f.as_str()))
            .collect();
        files.sort();
        let listed: Vec<&str> = OWN_SOURCE.iter().map(|(f, _)| *f).collect();
        assert_eq!(files, listed);
    }

    #[test]
    fn adr0471_i5_each_common_part_changes_the_key() {
        let base = || Common {
            own: &[("a.rs", "1")],
            library: &[("Mimoid.Eval", "2")],
            versions: &["0.1", "4.36.0"],
            axioms: &["propext"],
        };
        let keys = [
            base(),
            Common {
                own: &[("a.rs", "2")],
                ..base()
            },
            Common {
                library: &[("Mimoid.Eval", "3")],
                ..base()
            },
            Common {
                versions: &["0.2", "4.36.0"],
                ..base()
            },
            Common {
                versions: &["0.1", "4.37.0"],
                ..base()
            },
            Common {
                axioms: &["propext", "Quot.sound"],
                ..base()
            },
        ]
        .map(|c| c.key());
        assert_eq!(BTreeSet::from(keys).len(), keys.len());
    }

    /// `f0` to `f99`, where each calls the one with half its number.
    fn program() -> FrontendCoreModule {
        let func = |i: usize| FrontendFunc {
            name: format!("A__f{i}"),
            is_pub: false,
            params: vec![],
            param_types: vec![],
            ret_type: ValType::Unknown,
            constraints: vec![],
            erased_params: BTreeSet::new(),
            unique_params: BTreeSet::new(),
            assumes: vec![],
            inline_hint: InlineHint::None,
            body: match i {
                0 => FrontendExpr::IntLit(0),
                i => FrontendExpr::App {
                    func: format!("A__f{}", i / 2),
                    args: vec![],
                    is_tail: false,
                },
            },
        };
        FrontendCoreModule {
            schema_version: 2,
            source_lang: None,
            ctors: vec![],
            builtins: vec![],
            host_effects: vec![],
            funcs: (0..100).map(func).collect(),
            origins: vec![],
            cafs: vec![],
        }
    }

    /// A statement can name the number of a function.
    #[test]
    fn adr0474_i3_numbers_of_the_functions_change_the_key() {
        let dir = std::env::temp_dir().join(format!("mimoid-proof-number-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("S.lean"), "").unwrap();
        fs::write(dir.join("P.lean"), "").unwrap();
        let module = program();
        let last_key = |rows: &str| {
            let list = ProofList::parse(&dir.join("proofs.tsv"), rows).unwrap();
            let plan = Plan::new(&module, &list).unwrap();
            plan.keys(&Common::CURRENT).unwrap().pop().unwrap()
        };
        let row = "lean\tA__f5\tS.s\tP.p\n";
        let first = last_key(row);
        assert_eq!(last_key(&format!("# new\n{row}")), first);
        assert_ne!(last_key(&format!("lean\tA__f9\tS.s\tP.p\n{row}")), first);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn adr0471_a6_only_theorems_that_reach_a_change_have_a_new_key() {
        let dir = std::env::temp_dir().join(format!("mimoid-proof-keys-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("S.lean"), "").unwrap();
        fs::write(dir.join("P.lean"), "").unwrap();
        let rows: String = (0..100)
            .map(|i| format!("lean\tA__f{i}\tS.s\tP.p\n"))
            .collect();
        let list = ProofList::parse(&dir.join("proofs.tsv"), &rows).unwrap();
        let keys = |m: &FrontendCoreModule| {
            let plan = Plan::new(m, &list).unwrap();
            plan.keys(&Common::CURRENT).unwrap()
        };
        let mut module = program();
        let before = keys(&module);
        module.funcs[7].is_pub = true;
        let after = keys(&module);
        let changed: Vec<usize> = (0..100).filter(|i| before[*i] != after[*i]).collect();
        let reaches = |mut i: usize| {
            while i > 7 {
                i /= 2;
            }
            i == 7
        };
        let want: Vec<usize> = (0..100).filter(|i| reaches(*i)).collect();
        assert_eq!(changed, want);
        assert_eq!(
            want,
            [7, 14, 15, 28, 29, 30, 31, 56, 57, 58, 59, 60, 61, 62, 63]
        );
        let _ = fs::remove_dir_all(dir);
    }
}
