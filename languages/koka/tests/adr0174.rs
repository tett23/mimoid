//! Root ADR 0174: exact integers are released, and stay alive while they are used.

use mimoid::{CompileOptions, EmitKind, compile_frontend_core, link_frontend_modules};
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::fs;
use std::path::Path;
use std::process::Command;

const POW2: &str = r#"noinline fun pow2(k : int, a : int) : div int
  if k <= 0 then a else pow2(k - 1, a * 2)

"#;

fn compile(src: &str) -> Vec<mimoid::frontend_ir::FrontendCoreModule> {
    let src = format!("{POW2}{src}");
    compile_program(&FRONTEND, &[(Path::new("rc.kk"), &src)]).expect("compile Koka")
}

/// Calls the exported `released` twice as wasm and returns the bytes that stay in use.
fn heap_growth(src: &str, optimize: bool) -> i64 {
    let module = link_frontend_modules(&compile(src)).expect("link");
    let options = CompileOptions {
        optimize,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let out = compile_frontend_core(&module, &options).expect("compile to wasm");
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0174_koka_{}_{optimize}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("temp dir");
    fs::write(dir.join("rc.wasm"), &out.artifact).expect("write wasm");
    fs::write(
        dir.join("run.mjs"),
        r#"import fs from 'node:fs';
const module = new WebAssembly.Module(fs.readFileSync(process.argv[2]));
const imports = {};
for (const { module: from, name } of WebAssembly.Module.imports(module)) {
  (imports[from] ??= {})[name] = () => { throw new Error(`${from}.${name}`); };
}
const { exports } = new WebAssembly.Instance(module, imports);
exports.__mimoid_drop(exports.rc__released(7n));
const before = BigInt(exports.__mimoid_heap_in_use());
exports.__mimoid_drop(exports.rc__released(2n * 1000n + 1n));
console.log(String(BigInt(exports.__mimoid_heap_in_use()) - before));
"#,
    )
    .expect("write run.mjs");
    let run = Command::new("node")
        .arg(dir.join("run.mjs"))
        .arg(dir.join("rc.wasm"))
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    String::from_utf8_lossy(&run.stdout)
        .trim()
        .parse()
        .expect("byte count")
}

#[test]
fn adr0174_i6_koka_exact_integers_are_released() {
    let take_apart = r#"noinline fun one(c : int, x : int) : div int
  val p = if c > 3 then (x + 1, x + 2) else (x + 3, x + 1)
  match p
    (a, b) -> a - b

noinline fun repeat-one(n : int, acc : int, x : int) : div int
  if n <= 0 then acc else repeat-one(n - 1, acc + one(n, x), x)

pub fun released(n : int) : div int
  repeat-one(n, 0, pow2(100, 1))
"#;
    for optimize in [false, true] {
        assert_eq!(heap_growth(take_apart, optimize), 0, "optimize={optimize}");
    }
    assert_e2e_without_and_with_optimization(
        &compile(&format!(
            "{take_apart}\nfun main() : <div,console> ()\n  println(released(1000))\n"
        )),
        "-991\n",
    );

    let used_after = r#"noinline fun one(c : int, x : int) : div int
  val y = x + 1
  val p = if c > 3 then (y, x + 2) else (x + 3, y)
  val d = match p
    (a, b) -> a - b
  val z = x * 3
  val w = x * 5
  y + d + (z - z) + (w - w)

fun main() : <div,console> ()
  val b = pow2(100, 1)
  println(one(10, b) - b)
  println(one(1, b) - b)
  println(one(10, b) - b)
"#;
    assert_e2e_without_and_with_optimization(&compile(used_after), "0\n3\n0\n");
}
