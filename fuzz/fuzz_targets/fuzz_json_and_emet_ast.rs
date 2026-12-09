#![no_main]

use libfuzzer_sys::fuzz_target;
use mimoid::json::parse_json;
use mimoid::{CompileOptions, EmitKind, TargetTriple, compile_ast_json};

fuzz_target!(|data: &[u8]| {
    let owned;
    let s = match std::str::from_utf8(data) {
        Ok(valid) => valid,
        Err(_) => {
            owned = String::from_utf8_lossy(data);
            owned.as_ref()
        }
    };

    let _ = parse_json(s);

    let mut opts = CompileOptions::for_embedding();
    if let Some(&b) = data.first() {
        let targets = TargetTriple::all();
        opts.target = targets[(b as usize) % targets.len()];
        opts.optimize = (b & 0x10) != 0;
        if !matches!(
            opts.target,
            TargetTriple::Wasm32UnknownUnknown
                | TargetTriple::Wasm32Wasip1
                | TargetTriple::Wasm32Wasip2
        ) {
            opts.emit = EmitKind::Obj;
        }
    }
    let _ = compile_ast_json(s, &opts);
});
