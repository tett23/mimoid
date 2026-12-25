//! Scratch: compiles a program with the settings of ADR 0301.
use mimoid::{CompileOptions, EmitKind, MeteringMode, TargetTriple, TailCallMode, WasmStackMode, WasmSuspendSettings, compile_frontend_core, link_frontend_modules};
fn main() {
    std::thread::Builder::new().stack_size(512 << 20).spawn(|| {
        let a: Vec<String> = std::env::args().collect();
        let srcs: Vec<(std::path::PathBuf, String)> = a[4..].iter().map(|p| (p.into(), std::fs::read_to_string(p).unwrap())).collect();
        let refs: Vec<(&std::path::Path, &str)> = srcs.iter().map(|(p, s)| (p.as_path(), s.as_str())).collect();
        let mods = mimoid_hs::program::compile_program(&refs).unwrap();
        let m = link_frontend_modules(&mods).unwrap();
        for mode in a[3].split(',') {
            let mut o = CompileOptions { target: if a[1] == "p1" { TargetTriple::Wasm32Wasip1 } else { TargetTriple::Wasm32UnknownUnknown }, emit: if a[1] == "p1" { EmitKind::Exe } else { EmitKind::StaticLib }, ..CompileOptions::default() };
            let mut name = mode.to_owned();
            if let Some(x) = name.strip_suffix('T') { o.tail_call_mode = TailCallMode::PlainCall; name = x.to_owned(); }
            if let Some(x) = name.strip_suffix('M') { o.limits.metering = MeteringMode::Exact; name = x.to_owned(); }
            if name != "host" { o.wasm_stack = WasmStackMode::Heap; o.wasm_suspend = WasmSuspendSettings { limit: name.parse().unwrap(), count_frames: false }; }
            match compile_frontend_core(&m, &o) {
                Ok(out) => { println!("{mode} {}", out.artifact.len()); std::fs::write(format!("{}.{mode}.wasm", a[2]), out.artifact).unwrap(); }
                Err(e) => println!("{mode} error {e}"),
            }
        }
    }).unwrap().join().unwrap();
}
