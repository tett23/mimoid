//! ADR 0196: the entry functions of the WASI outputs run `mimoid_entry` once, and its value
//! decides how the program ends.

use mimoid::builtins::ValType;
use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr, FrontendFunc, InlineHint, MCORE_IR_SCHEMA_VERSION,
};
use mimoid::{CompileOptions, TargetTriple, compile_frontend_core};
use std::collections::BTreeSet;
use std::fs;
use std::process::{Command, Output};

/// Runs `_start` of a core module, or the `run` function of the core module inside a
/// component. Prints the result of `run`.
const RUN: &str = r#"
import fs from 'node:fs';
const bytes = fs.readFileSync(process.argv[2]);
const cores = [];
if (bytes[4] === 1) {
  cores.push(bytes);
} else {
  for (let at = 8; at < bytes.length;) {
    const id = bytes[at++];
    let size = 0;
    for (let shift = 0; ; shift += 7) {
      const byte = bytes[at++];
      size += (byte & 0x7f) << shift;
      if (byte < 0x80) break;
    }
    if (id === 1) cores.push(bytes.subarray(at, at + size));
    at += size;
  }
}
for (const core of cores) {
  const module = new WebAssembly.Module(core);
  const entry = WebAssembly.Module.exports(module)
    .map((e) => e.name)
    .find((name) => name === '_start' || name === 'wasi:cli/run@0.2.0#run');
  if (!entry) continue;
  let memory;
  const imports = {};
  for (const { module: from, name, kind } of WebAssembly.Module.imports(module)) {
    if (kind === 'memory') memory = new WebAssembly.Memory({ initial: 1024 });
    (imports[from] ??= {})[name] = kind === 'memory' ? memory : () => 0;
  }
  const wasi = imports.wasi_snapshot_preview1;
  if (wasi) {
    wasi.proc_exit = (code) => process.exit(code);
    wasi.fd_write = (fd, iovs, count, written) => {
      const view = new DataView(memory.buffer);
      let total = 0;
      for (let i = 0; i < count; i++) {
        const at = view.getUint32(iovs + 8 * i, true);
        const len = view.getUint32(iovs + 8 * i + 4, true);
        fs.writeSync(fd, new Uint8Array(memory.buffer, at, len).slice());
        total += len;
      }
      view.setUint32(written, total, true);
      return 0;
    };
  }
  const { exports } = new WebAssembly.Instance(module, imports);
  memory ??= exports.memory;
  const result = exports[entry]();
  if (result !== undefined) console.log(result);
}
"#;

fn func(name: &str, value: i64) -> FrontendFunc {
    FrontendFunc {
        name: name.to_owned(),
        is_pub: true,
        params: Vec::new(),
        param_types: Vec::new(),
        ret_type: ValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body: FrontendExpr::IntLit(value),
    }
}

fn run(funcs: Vec<FrontendFunc>, target: TargetTriple) -> Output {
    let module = FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION,
        source_lang: None,
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs,
        origins: Vec::new(),
        cafs: Vec::new(),
    };
    let options = CompileOptions {
        target,
        ..CompileOptions::default()
    };
    let out = compile_frontend_core(&module, &options).expect("compile");
    let name = std::thread::current().name().unwrap_or("t").to_owned();
    let dir = std::env::temp_dir().join(format!("mimoid_{name}_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    fs::write(dir.join("main.wasm"), &out.artifact).expect("write wasm");
    fs::write(dir.join("run.mjs"), RUN).expect("write run.mjs");
    let run = Command::new("node")
        .arg(dir.join("run.mjs"))
        .arg(dir.join("main.wasm"))
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    run
}

#[test]
fn adr0196_i10_wasip1_start_exits_with_the_entry_value() {
    for code in [0, 3] {
        let funcs = vec![func("main", 7), func("mimoid_entry", code)];
        let run = run(funcs, TargetTriple::Wasm32Wasip1);
        assert_eq!(run.status.code(), Some(code as i32), "{run:?}");
        assert_eq!(String::from_utf8_lossy(&run.stdout), "", "{run:?}");
    }
    let run = run(vec![func("main", 7)], TargetTriple::Wasm32Wasip1);
    assert_eq!(run.status.code(), Some(0), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "7\n", "{run:?}");
}

#[test]
fn adr0196_i10_wasip2_run_fails_unless_the_entry_value_is_zero() {
    for (value, result) in [(0, "0\n"), (1, "1\n"), (1 << 32, "1\n")] {
        let run = run(
            vec![func("mimoid_entry", value)],
            TargetTriple::Wasm32Wasip2,
        );
        assert!(run.status.success(), "{run:?}");
        assert_eq!(String::from_utf8_lossy(&run.stdout), result, "{value}");
    }
}
