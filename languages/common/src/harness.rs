//! Shared E2E execution helper verifying both Wasm32 (`node`) and native host executables.

use crate::cli::compile_to_host_native_exe;
use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, TargetTriple, compile_frontend_core, link_frontend_modules,
};
use std::fs;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static E2E_SEQ: AtomicUsize = AtomicUsize::new(0);

/// Compile `mods` (linked in order with `mods[0]` holding `mimoid_entry`) to both
/// `wasm32-unknown-unknown` (executed via `node`) and host native executable (`cc`-linked),
/// and assert both produce `expected_stdout`.
pub fn assert_e2e_wasm_and_native(mods: &[FrontendCoreModule], expected_stdout: &str) {
    let linked = if mods.len() == 1 {
        mods[0].clone()
    } else {
        link_frontend_modules(mods).expect("link frontend modules")
    };

    let seq = E2E_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!("mimoid_e2e_{}_{}", std::process::id(), seq));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("create e2e temp dir");

    let wasm_out = compile_frontend_core(
        &linked,
        &CompileOptions {
            optimize: true,
            target: TargetTriple::Wasm32UnknownUnknown,
            emit: EmitKind::StaticLib,
            ..CompileOptions::default()
        },
    )
    .expect("compile to wasm32-unknown-unknown");

    let wasm_path = tmp.join("mod.wasm");
    let js_path = tmp.join("run.mjs");
    fs::write(&wasm_path, &wasm_out.artifact).expect("write wasm");
    let wasm_lit = format!("{:?}", wasm_path.to_string_lossy());
    let js_src = format!(
        r#"import fs from 'node:fs';
const bytes = fs.readFileSync({wasm_lit});
let mem = null;
const dec = new TextDecoder('utf-8');
function readStr(ptrBig) {{
  const p = Number(ptrBig & 0xffffffffn);
  if (!p) return "";
  const dv = new DataView(mem.buffer);
  const len = dv.getUint32(p + 8, true);
  return dec.decode(new Uint8Array(mem.buffer, p + 16, len));
}}
const imports = {{
  golem_host: {{
    rt_putstr(sPtr) {{
      process.stdout.write(readStr(sPtr));
      return 0n;
    }}
  }}
}};
const {{ instance }} = await WebAssembly.instantiate(bytes, imports);
mem = instance.exports.memory;
instance.exports['mimoid_entry']();
"#
    );
    fs::write(&js_path, js_src).expect("write run.mjs");
    let wasm_res = Command::new("node")
        .arg(&js_path)
        .output()
        .expect("spawn node for wasm verification");
    assert!(
        wasm_res.status.success(),
        "node wasm execution failed: stderr={}",
        String::from_utf8_lossy(&wasm_res.stderr)
    );
    let wasm_stdout = String::from_utf8(wasm_res.stdout).expect("utf8 wasm stdout");

    let native_target = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    };
    let native_exe = tmp.join("native_bin");
    compile_to_host_native_exe(&linked, native_target, true, &native_exe)
        .expect("compile host native exe");
    let native_res = Command::new(&native_exe).output().expect("run native exe");
    assert!(
        native_res.status.success(),
        "native execution failed: stderr={}",
        String::from_utf8_lossy(&native_res.stderr)
    );
    let native_stdout = String::from_utf8(native_res.stdout).expect("utf8 native stdout");
    let _ = fs::remove_dir_all(&tmp);

    assert_eq!(wasm_stdout, expected_stdout, "Wasm32 stdout mismatch");
    assert_eq!(native_stdout, expected_stdout, "Native stdout mismatch");
}
