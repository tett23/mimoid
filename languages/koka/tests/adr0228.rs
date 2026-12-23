//! Root ADR 0228: node compiles the large functions behind `show` of a `float64` in little
//! memory.

#[path = "../../../tests/support/capped.rs"]
mod capped;

use mimoid::{
    CompileOptions, EmitKind, TargetTriple, compile_frontend_core, link_frontend_modules,
};
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use std::fs;
use std::path::Path;
use std::process::Command;

const RUN: &str = r"import fs from 'node:fs';
const module = new WebAssembly.Module(fs.readFileSync(process.argv[2]));
let memory;
const text = (b) => {
  const p = Number(b & 0xffffffffn);
  const size = new DataView(memory.buffer).getUint32(p + 8, true);
  return new TextDecoder().decode(new Uint8Array(memory.buffer, p + 16, size));
};
const imports = {};
for (const { module: from, name } of WebAssembly.Module.imports(module)) {
  (imports[from] ??= {})[name] = (s) => {
    if (name !== 'rt_putstr') return -1n;
    process.stdout.write(text(s));
    return 0n;
  };
}
const { exports } = new WebAssembly.Instance(module, imports);
memory = exports.memory;
exports.mimoid_entry();
";

/// Needs Node.js 26 or later. The optimizing compiler of Node.js 24 takes more than 1500 MiB
/// for the same module, and that of Node.js 22 nearly 500 MiB.
#[test]
fn adr0228_a3_float_show_uses_little_memory() {
    let src = "import std/num/float64\n\nfun main()\n  println(0.1 + 0.2)\n";
    let modules =
        compile_program(&FRONTEND, &[(Path::new("float-show.kk"), src)]).expect("compile Koka");
    let module = link_frontend_modules(&modules).expect("link");
    let options = CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        emit: EmitKind::Exe,
        ..CompileOptions::default()
    };
    let wasm = compile_frontend_core(&module, &options).expect("compile to wasm");
    let dir = std::env::temp_dir().join(format!("mimoid_adr0228_koka_{}", std::process::id()));
    fs::create_dir_all(&dir).expect("temp dir");
    fs::write(dir.join("m.wasm"), &wasm.artifact).expect("write wasm");
    fs::write(dir.join("run.mjs"), RUN).expect("write run.mjs");
    let (out, peak) = capped::output_below(
        Command::new("node")
            .arg(dir.join("run.mjs"))
            .arg(dir.join("m.wasm")),
        500,
    );
    let _ = fs::remove_dir_all(&dir);
    println!("node used {peak} MiB");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "0.30000000000000004\n",
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
