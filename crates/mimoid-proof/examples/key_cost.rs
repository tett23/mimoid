//! Prints how long a build waits for 100 theorems that are all in the cache, in seconds (root ADR
//! 0471 A5). `bin/proof-key-cost` runs this.
//!
//! The theorems reach 1,000 functions: the n-th one reaches all but the first 10n. Without Lean
//! nothing can be in the cache. Then this measures the same work up to the look into the cache,
//! and reads 100 files of the size of an entry in place of the entries.

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    FrontendAlt, FrontendCoreModule, FrontendCtor, FrontendExpr as E, FrontendFunc, InlineHint,
    IntKind, PrimOp,
};
use mimoid_proof::{Outcome, ProofList, ProofMode, check_proofs};
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::Instant;

const FUNCS: usize = 1000;
const THEOREMS: usize = 100;
const RUNS: usize = 21;

const SPEC: &str = "\
import Mimoid.Spec
open Mimoid
def Spec.Any (P : Program) (f : FnName) : Prop :=
  PartiallyComputes P f (fun _ (_ : Unit) => True) (fun _ _ => True)
";

fn var(x: &str) -> E {
    E::Var(x.to_owned())
}

/// `f xs n`, which goes through a list, calls the next function, and has about 60 expressions.
fn func(i: usize) -> FrontendFunc {
    let call = match i + 1 {
        FUNCS => var("n"),
        next => E::App {
            func: name(next),
            args: vec![var("rest"), var("t7")],
            is_tail: true,
        },
    };
    let sums = (0..8).rev().fold(call, |body, k| E::Let {
        name: format!("t{k}"),
        value: Box::new(E::Prim {
            op: PrimOp::Add,
            kind: IntKind::Wrap64,
            args: vec![
                match k {
                    0 => E::Force(Box::new(var("x"))),
                    k => var(&format!("t{}", k - 1)),
                },
                E::IntLit(k as i64),
            ],
        }),
        body: Box::new(body),
        purity: None,
    });
    let alt = |tag, ctor: &str, bindings: &[&str], body| FrontendAlt {
        tag,
        ctor_name: ctor.to_owned(),
        bindings: bindings.iter().map(|b| (*b).to_owned()).collect(),
        body,
    };
    FrontendFunc {
        name: name(i),
        is_pub: false,
        params: vec!["xs".to_owned(), "n".to_owned()],
        param_types: vec![ValType::Unknown; 2],
        ret_type: ValType::Unknown,
        constraints: vec![],
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: vec![],
        inline_hint: InlineHint::None,
        body: E::Case {
            scrutinee: Box::new(E::Force(Box::new(var("xs")))),
            alts: vec![
                alt(0, "Nil", &[], var("n")),
                alt(1, "Cons", &["x", "rest"], sums),
            ],
            default: None,
        },
    }
}

fn name(i: usize) -> String {
    format!("Main__step{i}")
}

fn module() -> FrontendCoreModule {
    let ctor = |name: &str, tag, fields: &[&str]| FrontendCtor {
        name: name.to_owned(),
        tag,
        arity: fields.len(),
        field_names: fields.iter().map(|f| (*f).to_owned()).collect(),
        field_types: vec![ValType::Unknown; fields.len()],
    };
    FrontendCoreModule {
        schema_version: 2,
        source_lang: None,
        ctors: vec![ctor("Nil", 0, &[]), ctor("Cons", 1, &["head", "tail"])],
        builtins: vec![],
        host_effects: vec![],
        funcs: (0..FUNCS).map(func).collect(),
        origins: vec![],
        cafs: vec![],
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("usage: key_cost <dir>");
    let dir = Path::new(&dir);
    fs::write(dir.join("Spec.lean"), SPEC).unwrap();
    let step = |i: usize| name(i * FUNCS / THEOREMS);
    let mut proof = "import Spec\nimport Prog\nopen Mimoid\n".to_owned();
    for i in 0..THEOREMS {
        proof += &format!(
            "theorem Proof.any{i} (_ : P.Has Prog.program) : Spec.Any P Prog.{} :=\n\
             \x20 fun _ _ _ _ _ => trivial\n",
            step(i)
        );
    }
    fs::write(dir.join("Proof.lean"), proof).unwrap();
    let rows: String = (0..THEOREMS)
        .map(|i| format!("lean\t{}\tSpec.Any\tProof.any{i}\n", step(i)))
        .collect();
    let list = dir.join("proofs.tsv");
    fs::write(&list, rows).unwrap();
    let module = module();

    let check = || {
        check_proofs(
            &module,
            &ProofList::read(&list).unwrap(),
            ProofMode::Changed,
        )
    };
    let first = check();
    let missing = match &first {
        Ok(_) => false,
        Err(e) if e.to_string().contains("is not installed") => true,
        Err(e) => panic!("{e}"),
    };
    let entry = |i: usize| dir.join(format!("entry{i}"));
    if missing {
        eprintln!("proof-key-cost: no Lean here: measured without the cache entries");
        (0..THEOREMS).for_each(|i| fs::write(entry(i), "total\n").unwrap());
    }
    let mut seconds: Vec<f64> = (0..RUNS)
        .map(|_| {
            let start = Instant::now();
            let result = check();
            if missing {
                (0..THEOREMS).for_each(|i| drop(fs::read_to_string(entry(i)).unwrap()));
            }
            let time = start.elapsed().as_secs_f64();
            if let Ok(table) = result {
                let cached = |p: &mimoid_proof::Proof| matches!(p.outcome(), Outcome::Cached(_));
                assert!(table.proofs().iter().all(cached));
            }
            time
        })
        .collect();
    seconds.sort_by(f64::total_cmp);
    println!("{:.4}", seconds[RUNS / 2]);
}
