use crate::wasm::{
    self, TailCallMode, WasmHostImportCollection, emit_section, write_str, write_u32_leb,
};
use mimoid_ir::CompileOptions;
use mimoid_ir::mcore::LowerError;
use mimoid_ir::mssa::SsaProgram;

/// Emits a WebAssembly Component Model binary (`wasm32-wasip2`) implementing `wasi:cli/run@0.2.0`.
pub fn emit_component(
    program: &SsaProgram,
    tail_mode: TailCallMode,
) -> Result<Vec<u8>, LowerError> {
    emit_component_with_imports(program, tail_mode, None)
}

pub fn emit_component_with_imports(
    program: &SsaProgram,
    tail_mode: TailCallMode,
    host_imports: Option<WasmHostImportCollection>,
) -> Result<Vec<u8>, LowerError> {
    let opts = CompileOptions {
        tail_call_mode: tail_mode,
        ..CompileOptions::default()
    };
    emit_component_with_options(program, &opts, host_imports)
}

/// Emits a component. Of `opts`, only the tail calls and the place of the frames of deep
/// evaluation (ADR 0301) are used.
pub fn emit_component_with_options(
    program: &SsaProgram,
    opts: &CompileOptions,
    host_imports: Option<WasmHostImportCollection>,
) -> Result<Vec<u8>, LowerError> {
    let (core_wasm, min_pages) =
        wasm::emit_component_core_with_imports(program, opts, host_imports)?;
    let mem_module = build_memory_provider_module(min_pages);

    let mut out = Vec::new();
    // Component preamble: magic "\0asm", version 0x0d 0x00, layer 0x01 0x00.
    out.extend_from_slice(b"\0asm\x0d\x00\x01\x00");

    // Core Module 0: memory provider; Core Module 1: compiled Emet module.
    emit_section(&mut out, 1, &mem_module);
    emit_section(&mut out, 1, &core_wasm);

    // Core Instance 0 = instantiate Core Module 0 with no arguments.
    let mut sec_cinst0 = Vec::new();
    write_u32_leb(&mut sec_cinst0, 1);
    sec_cinst0.push(0x00); // instantiate
    write_u32_leb(&mut sec_cinst0, 0); // module 0
    write_u32_leb(&mut sec_cinst0, 0); // 0 args
    emit_section(&mut out, 2, &sec_cinst0);

    // Core Memory 0 = alias core export instance 0 "memory".
    let mut sec_alias_mem = Vec::new();
    write_u32_leb(&mut sec_alias_mem, 1);
    sec_alias_mem.extend_from_slice(&[0x00, 0x02, 0x01]); // core memory, core export
    write_u32_leb(&mut sec_alias_mem, 0);
    write_str(&mut sec_alias_mem, "memory");
    emit_section(&mut out, 6, &sec_alias_mem);

    // Type 0: instance type for wasi:io/error@0.2.0 (export "error": sub resource).
    let mut sec_ty0 = Vec::new();
    write_u32_leb(&mut sec_ty0, 1);
    sec_ty0.push(0x42); // instancetype
    write_u32_leb(&mut sec_ty0, 1); // 1 decl
    sec_ty0.push(0x04); // exportdecl
    write_attr_name(&mut sec_ty0, "error");
    sec_ty0.extend_from_slice(&[0x03, 0x01]); // type (sub resource)
    emit_section(&mut out, 7, &sec_ty0);

    // Instance 0 = import "wasi:io/error@0.2.0" : instance (type 0).
    emit_import_instance(&mut out, "wasi:io/error@0.2.0", 0);

    // Type 1 = alias export instance 0 "error" (type).
    emit_alias_export(&mut out, 0x03, 0, "error");

    // Type 2: instance type for wasi:io/streams@0.2.0.
    let mut sec_ty2 = Vec::new();
    write_u32_leb(&mut sec_ty2, 1);
    sec_ty2.push(0x42); // instancetype
    write_u32_leb(&mut sec_ty2, 10); // 10 decls
    // local type 0 = alias outer 1 type 1 (error)
    sec_ty2.extend_from_slice(&[0x02, 0x03, 0x02]);
    write_u32_leb(&mut sec_ty2, 1);
    write_u32_leb(&mut sec_ty2, 1);
    // local type 1 = export "output-stream" (type (sub resource))
    sec_ty2.push(0x04);
    write_attr_name(&mut sec_ty2, "output-stream");
    sec_ty2.extend_from_slice(&[0x03, 0x01]);
    // local type 2 = own<error (0)>
    sec_ty2.extend_from_slice(&[0x01, 0x69]);
    write_u32_leb(&mut sec_ty2, 0);
    // local type 3 = variant stream-error { last-operation-failed(own<error>), closed }
    sec_ty2.extend_from_slice(&[0x01, 0x71]);
    write_u32_leb(&mut sec_ty2, 2);
    write_str(&mut sec_ty2, "last-operation-failed");
    sec_ty2.push(0x01); // some valtype
    write_u32_leb(&mut sec_ty2, 2);
    sec_ty2.push(0x00); // unused case immediate
    write_str(&mut sec_ty2, "closed");
    sec_ty2.push(0x00); // no payload
    sec_ty2.push(0x00);
    // local type 4 = export "stream-error" (type (eq 3))
    sec_ty2.push(0x04);
    write_attr_name(&mut sec_ty2, "stream-error");
    sec_ty2.extend_from_slice(&[0x03, 0x00]);
    write_u32_leb(&mut sec_ty2, 3);
    // local type 5 = borrow<output-stream (1)>
    sec_ty2.extend_from_slice(&[0x01, 0x68]);
    write_u32_leb(&mut sec_ty2, 1);
    // local type 6 = list<u8>
    sec_ty2.extend_from_slice(&[0x01, 0x70, 0x7D]);
    // local type 7 = result<_, stream-error (4)>
    sec_ty2.extend_from_slice(&[0x01, 0x6A, 0x00, 0x01]);
    write_u32_leb(&mut sec_ty2, 4);
    // local type 8 = func(self: borrow<output-stream>, contents: list<u8>) -> result<_, stream-error>
    sec_ty2.extend_from_slice(&[0x01, 0x40]);
    write_u32_leb(&mut sec_ty2, 2);
    write_str(&mut sec_ty2, "self");
    write_u32_leb(&mut sec_ty2, 5);
    write_str(&mut sec_ty2, "contents");
    write_u32_leb(&mut sec_ty2, 6);
    sec_ty2.push(0x00); // has result
    write_u32_leb(&mut sec_ty2, 7);
    // export "[method]output-stream.blocking-write-and-flush" (func (type 8))
    sec_ty2.push(0x04);
    write_attr_name(
        &mut sec_ty2,
        "[method]output-stream.blocking-write-and-flush",
    );
    sec_ty2.push(0x01);
    write_u32_leb(&mut sec_ty2, 8);
    emit_section(&mut out, 7, &sec_ty2);

    // Instance 1 = import "wasi:io/streams@0.2.0" : instance (type 2).
    emit_import_instance(&mut out, "wasi:io/streams@0.2.0", 2);
    // Type 3 = alias export instance 1 "output-stream" (type).
    emit_alias_export(&mut out, 0x03, 1, "output-stream");
    // Func 0 = alias export instance 1 "[method]output-stream.blocking-write-and-flush" (func).
    emit_alias_export(
        &mut out,
        0x01,
        1,
        "[method]output-stream.blocking-write-and-flush",
    );

    // Type 4: instance type for wasi:cli/stdout@0.2.0.
    let mut sec_ty4 = Vec::new();
    write_u32_leb(&mut sec_ty4, 1);
    sec_ty4.push(0x42);
    write_u32_leb(&mut sec_ty4, 4);
    // local type 0 = alias outer 1 type 3 (output-stream)
    sec_ty4.extend_from_slice(&[0x02, 0x03, 0x02]);
    write_u32_leb(&mut sec_ty4, 1);
    write_u32_leb(&mut sec_ty4, 3);
    // local type 1 = own<output-stream (0)>
    sec_ty4.extend_from_slice(&[0x01, 0x69]);
    write_u32_leb(&mut sec_ty4, 0);
    // local type 2 = func() -> own<output-stream>
    sec_ty4.extend_from_slice(&[0x01, 0x40]);
    write_u32_leb(&mut sec_ty4, 0);
    sec_ty4.push(0x00);
    write_u32_leb(&mut sec_ty4, 1);
    // export "get-stdout" (func (type 2))
    sec_ty4.push(0x04);
    write_attr_name(&mut sec_ty4, "get-stdout");
    sec_ty4.push(0x01);
    write_u32_leb(&mut sec_ty4, 2);
    emit_section(&mut out, 7, &sec_ty4);

    // Instance 2 = import "wasi:cli/stdout@0.2.0" : instance (type 4).
    emit_import_instance(&mut out, "wasi:cli/stdout@0.2.0", 4);
    // Func 1 = alias export instance 2 "get-stdout" (func).
    emit_alias_export(&mut out, 0x01, 2, "get-stdout");

    // Canonical lowering + resource.drop -> core funcs 0, 1, 2.
    let mut sec_canon_lower = Vec::new();
    write_u32_leb(&mut sec_canon_lower, 3);
    // core func 0: canon lower func 1 (get-stdout) []
    sec_canon_lower.extend_from_slice(&[0x01, 0x00]);
    write_u32_leb(&mut sec_canon_lower, 1);
    write_u32_leb(&mut sec_canon_lower, 0);
    // core func 1: canon lower func 0 (blocking-write-and-flush) [memory 0]
    sec_canon_lower.extend_from_slice(&[0x01, 0x00]);
    write_u32_leb(&mut sec_canon_lower, 0);
    write_u32_leb(&mut sec_canon_lower, 1);
    sec_canon_lower.push(0x03);
    write_u32_leb(&mut sec_canon_lower, 0);
    // core func 2: canon resource.drop type 3 (output-stream)
    sec_canon_lower.push(0x03);
    write_u32_leb(&mut sec_canon_lower, 3);
    emit_section(&mut out, 8, &sec_canon_lower);

    // Core Instance 1 (wasi_p2 shim) & Core Instance 2 (instantiate module 1).
    let mut sec_cinst12 = Vec::new();
    write_u32_leb(&mut sec_cinst12, 2);
    // core instance 1 = inlineexport
    sec_cinst12.push(0x01);
    write_u32_leb(&mut sec_cinst12, 3);
    write_str(&mut sec_cinst12, "get_stdout");
    sec_cinst12.push(0x00);
    write_u32_leb(&mut sec_cinst12, 0);
    write_str(&mut sec_cinst12, "write_flush");
    sec_cinst12.push(0x00);
    write_u32_leb(&mut sec_cinst12, 1);
    write_str(&mut sec_cinst12, "drop_stream");
    sec_cinst12.push(0x00);
    write_u32_leb(&mut sec_cinst12, 2);
    // core instance 2 = instantiate module 1 with env, wasi_p2
    sec_cinst12.push(0x00);
    write_u32_leb(&mut sec_cinst12, 1);
    write_u32_leb(&mut sec_cinst12, 2);
    write_str(&mut sec_cinst12, "env");
    sec_cinst12.push(0x12);
    write_u32_leb(&mut sec_cinst12, 0);
    write_str(&mut sec_cinst12, "wasi_p2");
    sec_cinst12.push(0x12);
    write_u32_leb(&mut sec_cinst12, 1);
    emit_section(&mut out, 2, &sec_cinst12);

    // Core Func 3 = alias core export instance 2 "wasi:cli/run@0.2.0#run".
    let mut sec_alias_run = Vec::new();
    write_u32_leb(&mut sec_alias_run, 1);
    sec_alias_run.extend_from_slice(&[0x00, 0x00, 0x01]);
    write_u32_leb(&mut sec_alias_run, 2);
    write_str(&mut sec_alias_run, "wasi:cli/run@0.2.0#run");
    emit_section(&mut out, 6, &sec_alias_run);

    // Type 5 = result; Type 6 = func() -> result.
    let mut sec_ty_run = Vec::new();
    write_u32_leb(&mut sec_ty_run, 2);
    sec_ty_run.extend_from_slice(&[0x6A, 0x00, 0x00]); // type 5: result
    sec_ty_run.push(0x40); // type 6: func() -> result
    write_u32_leb(&mut sec_ty_run, 0);
    sec_ty_run.push(0x00);
    write_u32_leb(&mut sec_ty_run, 5);
    emit_section(&mut out, 7, &sec_ty_run);

    // Func 2 = canon lift core func 3 [] type 6.
    let mut sec_lift = Vec::new();
    write_u32_leb(&mut sec_lift, 1);
    sec_lift.extend_from_slice(&[0x00, 0x00]);
    write_u32_leb(&mut sec_lift, 3);
    write_u32_leb(&mut sec_lift, 0);
    write_u32_leb(&mut sec_lift, 6);
    emit_section(&mut out, 8, &sec_lift);

    // Instance 3 = inlineexport "run" -> func 2.
    let mut sec_inst3 = Vec::new();
    write_u32_leb(&mut sec_inst3, 1);
    sec_inst3.push(0x01);
    write_u32_leb(&mut sec_inst3, 1);
    write_attr_name(&mut sec_inst3, "run");
    sec_inst3.push(0x01);
    write_u32_leb(&mut sec_inst3, 2);
    emit_section(&mut out, 5, &sec_inst3);

    // Export "wasi:cli/run@0.2.0" -> instance 3.
    let mut sec_exp = Vec::new();
    write_u32_leb(&mut sec_exp, 1);
    write_attr_name(&mut sec_exp, "wasi:cli/run@0.2.0");
    sec_exp.push(0x05);
    write_u32_leb(&mut sec_exp, 3);
    sec_exp.push(0x00); // inferred type
    emit_section(&mut out, 11, &sec_exp);

    Ok(out)
}

fn build_memory_provider_module(min_pages: u32) -> Vec<u8> {
    let mut m = Vec::new();
    m.extend_from_slice(b"\0asm\x01\x00\x00\x00");
    let mut sec_mem = Vec::new();
    write_u32_leb(&mut sec_mem, 1);
    sec_mem.push(0x00);
    write_u32_leb(&mut sec_mem, min_pages.max(1));
    emit_section(&mut m, 5, &sec_mem);

    let mut sec_exp = Vec::new();
    write_u32_leb(&mut sec_exp, 1);
    write_str(&mut sec_exp, "memory");
    sec_exp.push(0x02);
    write_u32_leb(&mut sec_exp, 0);
    emit_section(&mut m, 7, &sec_exp);
    m
}

fn write_attr_name(out: &mut Vec<u8>, name: &str) {
    out.push(0x00);
    write_str(out, name);
}

fn emit_import_instance(out: &mut Vec<u8>, name: &str, inst_ty_idx: u32) {
    let mut sec = Vec::new();
    write_u32_leb(&mut sec, 1);
    write_attr_name(&mut sec, name);
    sec.push(0x05); // instance
    write_u32_leb(&mut sec, inst_ty_idx);
    emit_section(out, 10, &sec);
}

fn emit_alias_export(out: &mut Vec<u8>, sort: u8, instance_idx: u32, name: &str) {
    let mut sec = Vec::new();
    write_u32_leb(&mut sec, 1);
    sec.push(sort);
    sec.push(0x00); // export
    write_u32_leb(&mut sec, instance_idx);
    write_str(&mut sec, name);
    emit_section(out, 6, &sec);
}
