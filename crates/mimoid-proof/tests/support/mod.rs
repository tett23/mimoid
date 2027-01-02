//! A small program and the directory of its proofs.

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    FrontendCoreModule, FrontendExpr as E, FrontendFunc, FrontendHostEffect, InlineHint, Purity,
};
use mimoid_proof::{ProofList, ProofMode, ProofTable, check_proofs};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub fn func(name: &str, params: &[&str], body: E) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        param_types: vec![ValType::Unknown; params.len()],
        ret_type: ValType::Unknown,
        constraints: vec![],
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: vec![],
        inline_hint: InlineHint::None,
        body,
    }
}

pub fn app(f: &str, args: Vec<E>) -> E {
    E::App {
        func: f.to_owned(),
        args,
        is_tail: false,
    }
}

pub fn module(funcs: Vec<FrontendFunc>) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: 2,
        source_lang: None,
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![FrontendHostEffect {
            eff: None,
            op: "clock".to_owned(),
            params: vec![],
            ret: ValType::Scalar,
            purity: Purity::MutOrHostEffect,
            import_module: None,
            import_name: None,
            metered: false,
        }],
        funcs,
        origins: vec![],
        cafs: vec![],
    }
}

/// `one x = 1`, `two x = one x`, `same x = x`, and `clock x`, which asks the host.
pub fn program() -> FrontendCoreModule {
    let x = || E::Var("x".to_owned());
    let clock = E::HostCall {
        eff: None,
        op: "clock".to_owned(),
        args: vec![],
    };
    module(vec![
        func("Main__one", &["x"], E::IntLit(1)),
        func("Main__two", &["x"], app("Main__one", vec![x()])),
        func("Main__same", &["x"], x()),
        func("Main__clock", &["x"], clock),
    ])
}

/// A specification of a lock, and its configuration for two threads.
#[allow(dead_code, reason = "not every test file uses them")]
pub const LOCK: &str = include_str!("../../../../formal/mcore/examples/lock/Lock.tla");
#[allow(dead_code, reason = "not every test file uses them")]
pub const LOCK_CFG: &str = include_str!("../../../../formal/mcore/examples/lock/Lock.cfg");

/// A directory with a list of proofs, which goes away with the value.
pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("proof-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn write(&self, name: &str, text: &str) -> &Self {
        fs::write(self.0.join(name), text).unwrap();
        self
    }

    pub fn list(&self) -> PathBuf {
        self.0.join("proofs.tsv")
    }

    pub fn check(
        &self,
        module: &FrontendCoreModule,
        mode: ProofMode,
    ) -> Result<ProofTable, String> {
        let list = ProofList::read(&self.list()).map_err(|e| e.to_string())?;
        check_proofs(module, &list, mode).map_err(|e| e.to_string())
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
