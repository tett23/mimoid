#![no_main]

use libfuzzer_sys::fuzz_target;
use mimoid::frontend_ir::parse_frontend_core_binary;
use mimoid::{
    CompileOptions, EmitKind, HostDispatchMode, MeteringMode, ResourceLimits, TargetTriple,
    TrapMode, compile_mcore_binary,
};

fn pick_target(b: u8) -> TargetTriple {
    let all = TargetTriple::all();
    all[(b as usize) % all.len()]
}

fn pick_emit(b: u8) -> EmitKind {
    match b % 5 {
        0 => EmitKind::Auto,
        1 => EmitKind::Exe,
        2 => EmitKind::Obj,
        3 => EmitKind::StaticLib,
        _ => EmitKind::SharedLib,
    }
}

fuzz_target!(|data: &[u8]| {
    let _ = parse_frontend_core_binary(data);

    let default_opts = CompileOptions::for_embedding();
    if let Ok(out) = compile_mcore_binary(data, &default_opts) {
        assert!(out.artifact.starts_with(b"\0asm\x01\0\0\0"));
    }

    if data.len() >= 3 {
        let target = pick_target(data[0]);
        let emit = pick_emit(data[1]);
        let flags = data[2];
        let metering = match flags & 0x03 {
            0 => MeteringMode::Disabled,
            1 => MeteringMode::Aggregated,
            _ => MeteringMode::Exact,
        };
        let trap_mode = if (flags & 0x04) == 0 {
            TrapMode::WasmTrap
        } else {
            TrapMode::StructuredError
        };
        let host_dispatch = if (flags & 0x08) == 0 {
            HostDispatchMode::ContextTable
        } else {
            HostDispatchMode::DirectExtern
        };
        let opts = CompileOptions {
            target,
            emit,
            optimize: (flags & 0x10) != 0,
            limits: ResourceLimits {
                metering,
                trap_mode,
                ..ResourceLimits::default()
            },
            host_dispatch,
            ..CompileOptions::for_embedding()
        };
        if let Ok(out) = compile_mcore_binary(&data[3..], &opts) {
            assert!(!out.artifact.is_empty());
        }
    }
});
