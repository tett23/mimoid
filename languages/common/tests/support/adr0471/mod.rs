//! A small program, the directory of its proofs, and the compiler that runs on them.

use mimoid::ValType;
use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr as E, FrontendFunc, FrontendHostEffect, InlineHint, Purity,
};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn func(name: &str, params: &[&str], body: E) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.iter().map(|p| (*p).to_owned()).collect(),
        param_types: vec![ValType::Scalar; params.len()],
        ret_type: ValType::Scalar,
        constraints: vec![],
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: vec![],
        inline_hint: InlineHint::None,
        body,
    }
}

/// `one x = 1`, `thread`, which asks the host, and an entry that calls both.
pub fn module() -> FrontendCoreModule {
    let app = |f: &str, args| E::App {
        func: f.to_owned(),
        args,
        is_tail: false,
    };
    let host = E::HostCall {
        eff: None,
        op: "rt_thread_self".to_owned(),
        args: vec![],
    };
    FrontendCoreModule {
        schema_version: 2,
        source_lang: None,
        ctors: vec![],
        builtins: vec![],
        host_effects: vec![FrontendHostEffect {
            eff: None,
            op: "rt_thread_self".to_owned(),
            params: vec![],
            ret: ValType::Scalar,
            purity: Purity::MutOrHostEffect,
            import_module: None,
            import_name: None,
            metered: false,
        }],
        funcs: vec![
            func(
                "mimoid_entry",
                &[],
                app("Main__one", vec![app("Main__thread", vec![])]),
            ),
            func("Main__thread", &[], host),
            func("Main__one", &["x"], E::IntLit(1)),
        ],
        origins: vec![],
        cafs: vec![],
    }
}

pub struct Dir(pub PathBuf);

impl Dir {
    pub fn new(name: &str) -> Self {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("adr0471-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let hex: String = (module().to_binary_bytes().iter())
            .map(|b| format!("{b:02x}"))
            .collect();
        fs::write(dir.join("main.hex"), hex).unwrap();
        fs::write(dir.join("SecretSpec.lean"), "import Mimoid.Spec\n").unwrap();
        fs::write(dir.join("SecretProof.lean"), "import Prog\n").unwrap();
        fs::write(
            dir.join("proofs.tsv"),
            "lean\tMain__one\tSecretSpec.One\tSecretProof.one\n",
        )
        .unwrap();
        Self(dir)
    }

    /// The compiler, which writes to `out`.
    pub fn compiler(&self, out: &str, flags: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_mcor-cli"));
        cmd.current_dir(&self.0);
        cmd.args(["main.hex", "-o", out]).args(flags);
        cmd
    }

    /// Runs `compiler`: whether it worked, and the messages.
    pub fn run(&self, compiler: &mut Command) -> (bool, String) {
        let run = compiler.output().unwrap();
        let text = String::from_utf8(run.stderr).unwrap();
        (run.status.success(), text)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Checks that the output has no name of a statement, a proof, or a Lean module.
pub fn assert_no_names(out: &str, bytes: &[u8]) {
    for name in [
        "SecretSpec",
        "SecretProof",
        "SecretLock",
        "SecretT",
        "Mimoid",
        "Computes",
    ] {
        let found = bytes.windows(name.len()).any(|w| w == name.as_bytes());
        assert!(!found, "{out} has {name}");
    }
}

/// The four kinds of output, and the textual form of the program.
pub const OUTPUTS: [(&str, &[&str]); 5] = [
    ("main", &[]),
    ("main.a", &["--emit", "staticlib"]),
    ("main.so", &["--emit", "sharedlib"]),
    ("main.wasm", &["--target", "wasm32-unknown-unknown"]),
    ("main.mcor", &["--emit", "mcor"]),
];

/// Replaces the list of `d` by one with a specification, which this writes as well.
#[allow(dead_code, reason = "not every test file uses it")]
pub fn write_spec(d: &Dir) {
    let spec = "---- MODULE SecretLock ----\nEXTENDS Naturals\nCONSTANT SecretT\nVARIABLE x\n\
                Init == x = 0\nNext == x' \\in SecretT\nFew == x < 3\n====\n";
    fs::write(d.0.join("SecretLock.tla"), spec).unwrap();
    let config = "CONSTANT SecretT = {1, 2}\nINIT Init\nNEXT Next\nINVARIANT Few\n";
    fs::write(d.0.join("SecretLock.cfg"), config).unwrap();
    let list = "tla\t-\tSecretLock.tla\tSecretLock.cfg\n";
    fs::write(d.0.join("proofs.tsv"), list).unwrap();
}
