//! Root ADR 0301: deep evaluation on Wasm with the frames on the heap.
//!
//! The expected output of the programs in `adr0301/` is that of GHC 9.10.3. The modules with
//! frames on the heap run with the default stack of Node.js, and those without in a `Worker`
//! with a large stack.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, ConcurrencyMode, DEFAULT_RUN_STACK_BYTES, EmitKind, MeteringMode, TailCallMode,
    TargetTriple, WasmStackMode, WasmSuspendSettings, compile_frontend_core, link_frontend_modules,
};
use mimoid_hs::program::{compile_program, compile_program_with_exports};
use mimoid_lang_common::cli::SourceText;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

const LISTS: &str = include_str!("adr0301/lists.hs");
const DEPTHS: &str = include_str!("adr0301/depths.hs");
const EXCEPTIONS: &str = include_str!("adr0301/exceptions.hs");
const TYPES: &str = include_str!("adr0301/types.hs");
const CELLS: &str = include_str!("adr0301/cells.hs");
const CYCLES: &str = include_str!("adr0301/cycles.hs");
const REFS: &str = include_str!("adr0301/refs.hs");
const CLOSURES: &str = include_str!("adr0301/clo.hs");
const STATE: &str = include_str!("adr0301/st.hs");
const TAIL: &str = include_str!("adr0301/tail.hs");
const LOCALS: &str = include_str!("adr0301/locals.hs");
const LIB: &str = include_str!("adr0301/Lib.hs");

const EXCEPTIONS_OUT: &str = r#""end"
"bottom"
"inner!!!!!!!!!!!!!!!!!!!!"
("again","again")
5000050000
"#;

/// Runs a module. `BIG` gives it a large stack. The script in `SCRIPT` gets the exports as `e`,
/// `say` to print a line, and `host` to answer `rt_does_file_exist`.
const RUNNER: &str = r#"
import fs from 'node:fs';
import { Worker, isMainThread } from 'node:worker_threads';
if (process.env.BIG === '1' && isMainThread) {
  const worker = new Worker(new URL(import.meta.url), { resourceLimits: { stackSizeMb: 1024 } });
  worker.on('error', (err) => { console.log('worker: ' + err); process.exitCode = 1; });
} else {
  const module = new WebAssembly.Module(fs.readFileSync(process.env.WASM));
  let memory;
  const host = { exists: () => 0n };
  const known = {
    rt_putstr(ptr) {
      const p = Number(ptr & 0xffffffffn);
      const len = new DataView(memory.buffer).getUint32(p + 8, true);
      fs.writeSync(1, new Uint8Array(memory.buffer, p + 16, len).slice());
      return 0n;
    },
    rt_hput_bytes(fd, buf, len) {
      const p = Number(buf & 0xffffffffn) + 16;
      if (len > 0n) fs.writeSync(Number(fd), new Uint8Array(memory.buffer, p, Number(len)).slice());
      return 0n;
    },
    rt_does_file_exist: () => host.exists(),
  };
  const imports = {};
  for (const { module: from, name } of WebAssembly.Module.imports(module)) {
    imports[from] ??= {};
    imports[from][name] = known[name] ?? (() => { throw new Error('import ' + name); });
  }
  const e = new WebAssembly.Instance(module, imports).exports;
  memory = e.memory;
  const say = (...xs) => fs.writeSync(1, xs.map(String).join(' ') + '\n');
  const int = (n) => (BigInt(n) << 1n) | 1n;
  const lib = (name, n) => e['Lib__' + name](int(n)) >> 1n;
  new Function('e', 'say', 'host', 'int', 'lib', process.env.SCRIPT)(e, say, host, int, lib);
}
"#;

const RUN_MAIN: &str = "e.mimoid_entry();";

/// Runs `SCRIPT` and returns what the module and the script wrote.
fn run(wasm: &[u8], big: bool, script: &str) -> String {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "mimoid_adr0301_{}_{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).expect("temp dir");
    fs::write(dir.join("mod.wasm"), wasm).expect("write wasm");
    fs::write(dir.join("run.mjs"), RUNNER).expect("write run.mjs");
    let out = Command::new("node")
        .arg(dir.join("run.mjs"))
        .env("WASM", dir.join("mod.wasm"))
        .env("BIG", if big { "1" } else { "0" })
        .env("SCRIPT", script)
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "node failed: {}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn on_big_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 * 1024 * 1024)
            .spawn_scoped(scope, f)
            .expect("spawn")
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

fn program(src: &str) -> FrontendCoreModule {
    let mods = compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile Haskell");
    link_frontend_modules(&mods).expect("link")
}

fn library() -> FrontendCoreModule {
    let exports: Vec<String> = Vec::new();
    let mods = compile_program_with_exports(&[SourceText::utf8("Lib.hs", LIB)], &exports)
        .expect("compile the library");
    link_frontend_modules(&mods).expect("link")
}

fn host() -> CompileOptions {
    CompileOptions {
        target: TargetTriple::Wasm32UnknownUnknown,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    }
}

fn heap() -> CompileOptions {
    CompileOptions {
        wasm_stack: WasmStackMode::Heap,
        ..host()
    }
}

/// Suspends at `limit` waiting calls, and counts the frames.
fn heap_at(limit: u32) -> CompileOptions {
    CompileOptions {
        wasm_suspend: WasmSuspendSettings {
            limit,
            count_frames: true,
        },
        ..heap()
    }
}

fn emit(module: &FrontendCoreModule, options: &CompileOptions) -> Vec<u8> {
    on_big_stack(|| {
        compile_frontend_core(module, options)
            .expect("compile to Wasm")
            .artifact
    })
}

/// Runs `src` with frames on the heap: with the limit of programs, and suspended at every call.
fn assert_prints(src: &str, want: &str) {
    let module = program(src);
    for options in [heap(), heap_at(1)] {
        let got = run(&emit(&module, &options), false, RUN_MAIN);
        assert_eq!(got, want, "limit {}", options.wasm_suspend.limit);
    }
}

#[test]
fn adr0301_i1_i2_deep_programs_match_ghc() {
    assert_prints(
        LISTS,
        "5000050000\n5000050000\nJust 100000\n(50000,50000)\n100000\n5000050000\n5000050000\n",
    );
    assert_prints(
        DEPTHS,
        "0\n1\n435\n465\n496\n4950\n5050\n5151\n20000100000\n",
    );
    assert_prints(CLOSURES, "100000\n5000150000\n100000\n100000\n");
    assert_prints(STATE, "5000050000\n30000\n30000\n5000050000\n");
    assert_prints(TAIL, "True\n500000500000\n1000000\n");
    assert_prints(LOCALS, "19650\n");
}

#[test]
fn adr0301_i1_exceptions_cross_suspended_frames() {
    assert_prints(EXCEPTIONS, EXCEPTIONS_OUT);
}

#[test]
fn adr0301_i1_frames_keep_every_value_type() {
    assert_prints(
        TYPES,
        "(5000550002,2.916962499500001e9,66669)\n2.5001000005e9\n",
    );
}

#[test]
fn adr0301_i1_i4_local_cells_and_cycles() {
    assert_prints(CELLS, "240000\n(409,522)\n");
    // The cycle collection starts every 1,000 cells, and checks the counts (ADR 0209). It must
    // keep what only a frame on the heap refers to.
    let script = "e.mimoid_entry(); e.__mimoid_collect_cycles(); say(e.__mimoid_heap_in_use());";
    for (src, printed) in [
        (CYCLES, "135000\n1849760\n22197\n"),
        (REFS, "29400\n135000\n"),
    ] {
        let module = program(src);
        let output = |mut options: CompileOptions, big: bool| {
            options.cycle_settings.min_made = 1000;
            options.cycle_settings.check = true;
            run(&emit(&module, &options), big, script)
        };
        let want = output(host(), true);
        assert!(want.starts_with(printed), "{want}");
        for options in [heap(), heap_at(1)] {
            assert_eq!(output(options, false), want);
        }
    }
}

#[test]
fn adr0301_i1_without_tail_calls() {
    let module = program(TAIL);
    let options = CompileOptions {
        tail_call_mode: TailCallMode::PlainCall,
        ..heap()
    };
    assert_eq!(
        run(&emit(&module, &options), false, RUN_MAIN),
        "True\n500000500000\n1000000\n"
    );
}

/// The depth at which the limit stops the program, and the fuel that is left, do not depend on
/// where the frames are.
#[test]
fn adr0301_i1_metering_matches_host() {
    let module = library();
    let script = r"
        for (const [n, depth, heap] of [[15000, 60000, 0n], [70000, 60000, 0n], [15000, 0, 0n], [25, 100, 0n], [110, 100, 0n]]) {
            e.__mimoid_reset_heap();
            e.__mimoid_set_limits(1000000000n, depth, heap);
            let got;
            try { got = lib('nested', n); } catch (err) { got = err.constructor.name; }
            say(n, got, e.__mimoid_last_error(), e.__mimoid_remaining_fuel());
        }";
    let metered = |options: CompileOptions| {
        let mut options = options;
        options.limits.metering = MeteringMode::Exact;
        options
    };
    let want = run(&emit(&module, &metered(host())), true, script);
    assert!(
        want.contains("15000 507164 0 ")
            && want.contains("\n25 325 0 ")
            && want.contains("70000 RuntimeError 2 "),
        "{want}"
    );
    for options in [heap(), heap_at(1)] {
        let got = run(&emit(&module, &metered(options)), false, script);
        assert_eq!(got, want);
    }
}

/// A host function that a deep evaluation calls starts another deep evaluation.
#[test]
fn adr0301_i1_i4_calls_from_the_host() {
    let module = library();
    let script = r"
        const start = e.__mimoid_heap_in_use();
        host.exists = () => {
            say('inside', lib('sumTo', 100000));
            return 1n;
        };
        say(lib('asking', 100000));
        say(lib('asking', 10));
        say(lib('boom', 100000), e.__mimoid_last_error());
        say(lib('sumTo', 100000), e.__mimoid_last_error());
        say(e.__mimoid_heap_in_use() - start);";
    let want = run(&emit(&module, &host()), true, script);
    assert!(
        want.contains("inside 35000\n") && want.contains("\n35001\n"),
        "{want}"
    );
    for options in [heap(), heap_at(1)] {
        assert_eq!(run(&emit(&module, &options), false, script), want);
    }
}

#[test]
fn adr0301_i1_i4_heap_limit_and_reset() {
    let module = library();
    let script = r"
        for (let i = 0; i < 3; i++) {
            e.__mimoid_reset_heap();
            e.__mimoid_set_limits(1000000000n, 1000000, 2000000n);
            try { say(lib('sumTo', 100000)); } catch (err) { say(err.constructor.name, e.__mimoid_last_error()); }
            e.__mimoid_reset_heap();
            e.__mimoid_set_limits(1000000000n, 1000000, 0n);
            say(lib('sumTo', 100000), e.__mimoid_last_error());
        }";
    let mut options = heap();
    options.limits.metering = MeteringMode::Exact;
    assert_eq!(
        run(&emit(&module, &options), false, script),
        "RuntimeError 4\n35000 0\n".repeat(3)
    );
}

/// The settings of the frames change nothing without `WasmStackMode::Heap`: the pass that
/// rewrites the finished module does not run.
#[test]
fn adr0301_i3_host_mode_is_unchanged() {
    let module = library();
    let plain = emit(&module, &host());
    let settings = CompileOptions {
        wasm_stack: WasmStackMode::Host,
        wasm_suspend: WasmSuspendSettings {
            limit: 1,
            count_frames: true,
        },
        ..host()
    };
    assert_eq!(plain, emit(&module, &settings));
    assert_ne!(plain, emit(&module, &heap()));
}

#[test]
fn adr0301_i4_no_frame_is_left() {
    let script =
        "e.mimoid_entry(); e.__mimoid_collect_cycles(); say('heap', e.__mimoid_heap_in_use());";
    for src in [LISTS, EXCEPTIONS, TYPES, CELLS, CYCLES, CLOSURES, STATE] {
        let module = program(src);
        let want = run(&emit(&module, &host()), true, script);
        for options in [heap(), heap_at(1)] {
            assert_eq!(run(&emit(&module, &options), false, script), want);
        }
    }
}

#[test]
fn adr0301_i5_no_new_imports() {
    let script = "for (const i of WebAssembly.Module.imports(new WebAssembly.Module(
        process.getBuiltinModule('fs').readFileSync(process.env.WASM)))) say(i.module, i.name, i.kind);";
    for module in [library(), program(EXCEPTIONS)] {
        let want = run(&emit(&module, &host()), false, script);
        assert!(!want.is_empty());
        assert_eq!(run(&emit(&module, &heap()), false, script), want);
    }
}

#[test]
fn adr0301_i6_frames_grow_linearly() {
    let counts = |n: u32| -> Vec<f64> {
        let src = EXCEPTIONS.replace("run 100000", &format!("run {n}"));
        let script = "e.mimoid_entry();
            say('frames', e.__mimoid_suspended_frames(), e.__mimoid_suspended_bytes() >>> 0);";
        let out = run(
            &emit(&program(&src), &heap_at(WasmSuspendSettings::DEFAULT.limit)),
            false,
            script,
        );
        let line = out.lines().last().expect("a line");
        line.split(' ')
            .skip(1)
            .map(|x| x.parse().expect("a number"))
            .collect()
    };
    let (small, large) = (counts(10_000), counts(80_000));
    for (a, b) in small.iter().zip(&large) {
        let ratio = b / a;
        assert!((7.2..=8.8).contains(&ratio), "{small:?} {large:?}");
    }
}

#[test]
fn adr0301_a1_unsupported_targets() {
    let message = "--wasm-stack heap needs a single-threaded Wasm target (ADR 0301)";
    let module = library();
    let native = CompileOptions {
        target: TargetTriple::X86_64UnknownLinuxGnu,
        run_stack_bytes: DEFAULT_RUN_STACK_BYTES,
        ..heap()
    };
    let threads = CompileOptions {
        concurrency: ConcurrencyMode::MultiThread,
        ..heap()
    };
    for options in [native, threads] {
        let err = compile_frontend_core(&module, &options).expect_err("must be rejected");
        assert!(err.to_string().contains(message), "{err}");
    }
    let run = |target: &str, stack: &str| {
        let out = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
            .args(["/dev/null", "-o", "/dev/null", "--target", target])
            .args(["--wasm-stack", stack])
            .output()
            .expect("run mimoid-hs");
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    assert_eq!(
        run("x86_64-unknown-linux-gnu", "heap"),
        format!("haskell: {message}\n")
    );
    assert_eq!(
        run("wasm32-unknown-unknown", "deep"),
        "haskell: unknown --wasm-stack 'deep'\n"
    );
}
