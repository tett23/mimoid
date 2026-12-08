use crate::builtins::ValType;
use crate::mcore::{LowerError, PrimOp};
use crate::mssa::{
    BlockId, SsaFunc, SsaInst, SsaProgram, SsaTerm, TAG_TRAMP_DONE, TAG_TRAMP_MORE, TAG_TRAMP_PACK,
    VReg,
};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TailCallMode {
    #[default]
    ReturnCall,
    PlainCall,
}

const VALTYPE_I32: u8 = 0x7F;
const VALTYPE_I64: u8 = 0x7E;
const BLOCKTYPE_EMPTY: u8 = 0x40;
const TAG_STRING: i32 = 0x5354_5200_u32 as i32; // "STR\0"
const TAG_CLOSURE: i32 = 0x434C_4F53_u32 as i32; // "CLOS"

const DATA_BASE: i32 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WasmFlavor {
    UnknownUnknown,
    WasiP1,
    ComponentCore,
}

#[derive(Debug, Clone, Copy)]
struct RtFns {
    alloc: u32,
    drop_reuse: u32,
    append: u32,
    str_eq: u32,
    apply1: u32,
    list_length: u32,
    list_reverse: u32,
    list_range: u32,
    apply1_step: u32,
    dup: u32,
    drop: u32,
}

impl RtFns {
    const fn with_base(base: u32) -> Self {
        Self {
            alloc: base,
            drop_reuse: base + 1,
            append: base + 2,
            str_eq: base + 3,
            apply1: base + 4,
            list_length: base + 5,
            list_reverse: base + 6,
            list_range: base + 7,
            apply1_step: base + 8,
            dup: base + 9,
            drop: base + 10,
        }
    }
}

const RT_HELPER_COUNT: u32 = 11;

pub fn emit_wasm(program: &SsaProgram, tail_mode: TailCallMode) -> Result<Vec<u8>, LowerError> {
    emit_wasm_with_flavor(program, tail_mode, WasmFlavor::UnknownUnknown).map(|(b, _)| b)
}

pub fn emit_wasm_wasip1(
    program: &SsaProgram,
    tail_mode: TailCallMode,
) -> Result<Vec<u8>, LowerError> {
    emit_wasm_with_flavor(program, tail_mode, WasmFlavor::WasiP1).map(|(b, _)| b)
}

pub fn emit_wasm_for_component(
    program: &SsaProgram,
    tail_mode: TailCallMode,
) -> Result<(Vec<u8>, u32), LowerError> {
    emit_wasm_with_flavor(program, tail_mode, WasmFlavor::ComponentCore)
}

fn emit_wasm_with_flavor(
    program: &SsaProgram,
    tail_mode: TailCallMode,
    flavor: WasmFlavor,
) -> Result<(Vec<u8>, u32), LowerError> {
    let mut out = Vec::new();
    out.extend_from_slice(b"\0asm\x01\x00\x00\x00");

    let import_func_count: u32 = match flavor {
        WasmFlavor::UnknownUnknown => 0,
        WasmFlavor::WasiP1 => 2,
        WasmFlavor::ComponentCore => 3,
    };
    let rt = RtFns::with_base(import_func_count);
    let user_fn_base = import_func_count + RT_HELPER_COUNT;

    let mut fn_indices: BTreeMap<String, u32> = BTreeMap::new();
    for (i, func) in program.funcs.iter().enumerate() {
        fn_indices.insert(func.name.clone(), user_fn_base + i as u32);
    }

    // Build closure dispatch adapters for user functions with arity >= 1.
    let mut adapter_indices: BTreeMap<String, u32> = BTreeMap::new();
    let mut adapter_funcs: Vec<&SsaFunc> = Vec::new();
    let adapter_base = user_fn_base + program.funcs.len() as u32;
    for func in &program.funcs {
        if !func.params.is_empty() {
            let table_idx = adapter_funcs.len() as u32;
            adapter_indices.insert(func.name.clone(), table_idx);
            adapter_funcs.push(func);
        }
    }
    let entry_fn_idx = adapter_base + adapter_funcs.len() as u32;

    // Collect static string/bignum literals into Wasm Data segment starting at DATA_BASE.
    let mut static_data: Vec<u8> = Vec::new();
    let mut string_addrs: BTreeMap<String, i32> = BTreeMap::new();
    for func in &program.funcs {
        for bb in &func.blocks {
            for inst in &bb.insts {
                if let SsaInst::ConstStr { text, .. } = inst
                    && !string_addrs.contains_key(text)
                {
                    let addr = DATA_BASE + static_data.len() as i32;
                    string_addrs.insert(text.clone(), addr);
                    // Header: [rc=i32::MAX, tag=TAG_STRING, byte_len, 0] + UTF-8 bytes + 8-byte pad
                    static_data.extend_from_slice(&i32::MAX.to_le_bytes());
                    static_data.extend_from_slice(&TAG_STRING.to_le_bytes());
                    let bytes = text.as_bytes();
                    static_data.extend_from_slice(&(bytes.len() as i32).to_le_bytes());
                    static_data.extend_from_slice(&0i32.to_le_bytes());
                    static_data.extend_from_slice(bytes);
                    while !static_data.len().is_multiple_of(8) {
                        static_data.push(0);
                    }
                }
            }
        }
    }
    let heap_init = DATA_BASE + static_data.len() as i32;
    let min_pages = (heap_init as u32).div_ceil(65536).max(1);

    // Type table
    let mut types: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let ty_i32_to_i32 = intern_type(&mut types, vec![VALTYPE_I32], vec![VALTYPE_I32]);
    let ty_i64_to_i64 = intern_type(&mut types, vec![VALTYPE_I64], vec![VALTYPE_I64]);
    let ty_i64_i64_to_i64 = intern_type(
        &mut types,
        vec![VALTYPE_I64, VALTYPE_I64],
        vec![VALTYPE_I64],
    );
    let ty_adapter = intern_type(
        &mut types,
        vec![VALTYPE_I32, VALTYPE_I64],
        vec![VALTYPE_I64],
    );
    let ty_void = intern_type(&mut types, vec![], vec![]);
    let ty_empty_to_i32 = intern_type(&mut types, vec![], vec![VALTYPE_I32]);
    let ty_i32_to_void = intern_type(&mut types, vec![VALTYPE_I32], vec![]);
    let ty_i64_to_void = intern_type(&mut types, vec![VALTYPE_I64], vec![]);
    let ty_fd_write = intern_type(
        &mut types,
        vec![VALTYPE_I32, VALTYPE_I32, VALTYPE_I32, VALTYPE_I32],
        vec![VALTYPE_I32],
    );
    let ty_write_flush = intern_type(
        &mut types,
        vec![VALTYPE_I32, VALTYPE_I32, VALTYPE_I32, VALTYPE_I32],
        vec![],
    );

    let mut func_type_indices = vec![
        ty_i32_to_i32,     // $rt_alloc
        ty_i64_to_i64,     // $rt_drop_reuse
        ty_i64_i64_to_i64, // $rt_append
        ty_i64_i64_to_i64, // $rt_str_eq
        ty_i64_i64_to_i64, // $rt_apply1
        ty_i64_to_i64,     // $rt_list_length
        ty_i64_to_i64,     // $rt_list_reverse
        ty_i64_i64_to_i64, // $rt_list_range
        ty_i64_i64_to_i64, // $rt_apply1_step
        ty_i64_to_void,    // $rt_dup
        ty_i64_to_void,    // $rt_drop
    ];
    for func in &program.funcs {
        let params = vec![VALTYPE_I64; func.params.len()];
        func_type_indices.push(intern_type(&mut types, params, vec![VALTYPE_I64]));
    }
    for _ in &adapter_funcs {
        func_type_indices.push(ty_adapter);
    }
    let main_zero_arg = program
        .funcs
        .iter()
        .find(|f| f.name == "main" && f.params.is_empty())
        .and_then(|_| fn_indices.get("main").copied());
    match flavor {
        WasmFlavor::UnknownUnknown => {}
        WasmFlavor::WasiP1 => func_type_indices.push(ty_void),
        WasmFlavor::ComponentCore => func_type_indices.push(ty_empty_to_i32),
    }

    // Section 1: Type
    let mut sec_type = Vec::new();
    write_u32_leb(&mut sec_type, types.len() as u32);
    for (params, results) in &types {
        sec_type.push(0x60);
        write_u32_leb(&mut sec_type, params.len() as u32);
        sec_type.extend_from_slice(params);
        write_u32_leb(&mut sec_type, results.len() as u32);
        sec_type.extend_from_slice(results);
    }
    emit_section(&mut out, 1, &sec_type);

    // Section 2: Import (for WASI Preview 1 or Component Core)
    match flavor {
        WasmFlavor::UnknownUnknown => {}
        WasmFlavor::WasiP1 => {
            let mut sec_imp = Vec::new();
            write_u32_leb(&mut sec_imp, 2);
            write_import_func(
                &mut sec_imp,
                "wasi_snapshot_preview1",
                "fd_write",
                ty_fd_write,
            );
            write_import_func(
                &mut sec_imp,
                "wasi_snapshot_preview1",
                "proc_exit",
                ty_i32_to_void,
            );
            emit_section(&mut out, 2, &sec_imp);
        }
        WasmFlavor::ComponentCore => {
            let mut sec_imp = Vec::new();
            write_u32_leb(&mut sec_imp, 4);
            write_import_func(&mut sec_imp, "wasi_p2", "get_stdout", ty_empty_to_i32);
            write_import_func(&mut sec_imp, "wasi_p2", "write_flush", ty_write_flush);
            write_import_func(&mut sec_imp, "wasi_p2", "drop_stream", ty_i32_to_void);
            write_str(&mut sec_imp, "env");
            write_str(&mut sec_imp, "memory");
            sec_imp.push(0x02); // mem
            sec_imp.push(0x00); // min only
            write_u32_leb(&mut sec_imp, min_pages);
            emit_section(&mut out, 2, &sec_imp);
        }
    }

    // Section 3: Function
    let mut sec_func = Vec::new();
    write_u32_leb(&mut sec_func, func_type_indices.len() as u32);
    for ty_idx in func_type_indices {
        write_u32_leb(&mut sec_func, ty_idx);
    }
    emit_section(&mut out, 3, &sec_func);

    // Section 4: Table (1 funcref table for closure adapters)
    if !adapter_funcs.is_empty() {
        let mut sec_table = Vec::new();
        write_u32_leb(&mut sec_table, 1);
        sec_table.push(0x70); // funcref
        sec_table.push(0x00); // min only
        write_u32_leb(&mut sec_table, adapter_funcs.len() as u32);
        emit_section(&mut out, 4, &sec_table);
    }

    // Section 5: Memory (local memory unless imported by ComponentCore)
    if flavor != WasmFlavor::ComponentCore {
        let mut sec_mem = Vec::new();
        write_u32_leb(&mut sec_mem, 1);
        sec_mem.push(0x00);
        write_u32_leb(&mut sec_mem, min_pages);
        emit_section(&mut out, 5, &sec_mem);
    }

    // Section 6: Global ($heap_ptr: mut i32)
    let mut sec_global = Vec::new();
    write_u32_leb(&mut sec_global, 1);
    sec_global.push(VALTYPE_I32);
    sec_global.push(0x01);
    sec_global.push(0x41);
    write_i32_leb(&mut sec_global, heap_init);
    sec_global.push(0x0B);
    emit_section(&mut out, 6, &sec_global);

    // Section 7: Export
    let mut exports: Vec<(String, u8, u32)> = Vec::new();
    if flavor != WasmFlavor::ComponentCore {
        exports.push(("memory".to_owned(), 0x02, 0));
    }
    match flavor {
        WasmFlavor::UnknownUnknown => {}
        WasmFlavor::WasiP1 => exports.push(("_start".to_owned(), 0x00, entry_fn_idx)),
        WasmFlavor::ComponentCore => {
            exports.push(("wasi:cli/run@0.2.0#run".to_owned(), 0x00, entry_fn_idx));
        }
    }
    for (i, func) in program.funcs.iter().enumerate() {
        if func.is_pub || func.name == "main" {
            exports.push((func.name.clone(), 0x00, user_fn_base + i as u32));
        }
    }
    let mut sec_export = Vec::new();
    write_u32_leb(&mut sec_export, exports.len() as u32);
    for (name, kind, idx) in exports {
        write_u32_leb(&mut sec_export, name.len() as u32);
        sec_export.extend_from_slice(name.as_bytes());
        sec_export.push(kind);
        write_u32_leb(&mut sec_export, idx);
    }
    emit_section(&mut out, 7, &sec_export);

    // Section 9: Element (populate funcref table with adapters)
    if !adapter_funcs.is_empty() {
        let mut sec_elem = Vec::new();
        write_u32_leb(&mut sec_elem, 1);
        write_u32_leb(&mut sec_elem, 0); // active segment, table 0
        sec_elem.push(0x41);
        write_i32_leb(&mut sec_elem, 0);
        sec_elem.push(0x0B);
        write_u32_leb(&mut sec_elem, adapter_funcs.len() as u32);
        for idx in 0..adapter_funcs.len() {
            write_u32_leb(&mut sec_elem, adapter_base + idx as u32);
        }
        emit_section(&mut out, 9, &sec_elem);
    }

    // Section 10: Code
    let has_entry = flavor != WasmFlavor::UnknownUnknown;
    let total_funcs = RT_HELPER_COUNT as usize
        + program.funcs.len()
        + adapter_funcs.len()
        + usize::from(has_entry);
    let mut sec_code = Vec::new();
    write_u32_leb(&mut sec_code, total_funcs as u32);

    let helpers = [
        build_rt_alloc(),
        build_rt_drop_reuse(),
        build_rt_append(rt),
        build_rt_str_eq(),
        build_rt_apply1(!adapter_funcs.is_empty(), ty_adapter, rt),
        build_rt_list_length(),
        build_rt_list_reverse(rt),
        build_rt_list_range(rt),
        build_rt_apply1_step(!adapter_funcs.is_empty(), ty_adapter, rt),
        build_rt_rc_adjust(true),
        build_rt_rc_adjust(false),
    ];
    for h in helpers {
        write_u32_leb(&mut sec_code, h.len() as u32);
        sec_code.extend_from_slice(&h);
    }

    let mut fn_arities = BTreeMap::new();
    let mut fn_step_ids = BTreeMap::new();
    for func in &program.funcs {
        fn_arities.insert(func.name.clone(), func.params.len());
        let step_id = if func.returns_bounce {
            adapter_indices.get(&func.name).map_or(-1, |&id| id as i32)
        } else if let Some(sf) = &func.step_func {
            adapter_indices.get(sf).map_or(-1, |&id| id as i32)
        } else {
            -1
        };
        fn_step_ids.insert(func.name.clone(), step_id);
    }

    let mod_env = WasmEmitEnv {
        fn_indices: &fn_indices,
        fn_arities: &fn_arities,
        adapter_indices: &adapter_indices,
        fn_step_ids: &fn_step_ids,
        string_addrs: &string_addrs,
        rt,
        tail_mode,
    };

    for func in &program.funcs {
        let body = build_ssa_func_body(func, &mod_env)?;
        write_u32_leb(&mut sec_code, body.len() as u32);
        sec_code.extend_from_slice(&body);
    }

    for func in &adapter_funcs {
        let target_idx = fn_indices[&func.name];
        let body = build_closure_adapter(target_idx, func.params.len());
        write_u32_leb(&mut sec_code, body.len() as u32);
        sec_code.extend_from_slice(&body);
    }
    match flavor {
        WasmFlavor::UnknownUnknown => {}
        WasmFlavor::WasiP1 => {
            let body = build_wasip1_start(main_zero_arg);
            write_u32_leb(&mut sec_code, body.len() as u32);
            sec_code.extend_from_slice(&body);
        }
        WasmFlavor::ComponentCore => {
            let body = build_wasip2_run(main_zero_arg);
            write_u32_leb(&mut sec_code, body.len() as u32);
            sec_code.extend_from_slice(&body);
        }
    }
    emit_section(&mut out, 10, &sec_code);

    // Section 11: Data
    if !static_data.is_empty() {
        let mut sec_data = Vec::new();
        write_u32_leb(&mut sec_data, 1);
        sec_data.push(0x00); // active segment, memory 0
        sec_data.push(0x41);
        write_i32_leb(&mut sec_data, DATA_BASE);
        sec_data.push(0x0B);
        write_u32_leb(&mut sec_data, static_data.len() as u32);
        sec_data.extend_from_slice(&static_data);
        emit_section(&mut out, 11, &sec_data);
    }

    Ok((out, min_pages))
}

fn intern_type(types: &mut Vec<(Vec<u8>, Vec<u8>)>, params: Vec<u8>, results: Vec<u8>) -> u32 {
    if let Some(pos) = types
        .iter()
        .position(|(p, r)| p == &params && r == &results)
    {
        return pos as u32;
    }
    let idx = types.len() as u32;
    types.push((params, results));
    idx
}

pub(crate) fn emit_section(out: &mut Vec<u8>, id: u8, payload: &[u8]) {
    out.push(id);
    write_u32_leb(out, payload.len() as u32);
    out.extend_from_slice(payload);
}

pub(crate) fn write_str(out: &mut Vec<u8>, s: &str) {
    write_u32_leb(out, s.len() as u32);
    out.extend_from_slice(s.as_bytes());
}

fn write_import_func(out: &mut Vec<u8>, module: &str, name: &str, ty_idx: u32) {
    write_str(out, module);
    write_str(out, name);
    out.push(0x00); // func
    write_u32_leb(out, ty_idx);
}

pub(crate) fn write_u32_leb(out: &mut Vec<u8>, mut val: u32) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if val == 0 {
            break;
        }
    }
}

fn write_i32_leb(out: &mut Vec<u8>, mut val: i32) {
    loop {
        let byte = (val & 0x7F) as u8;
        val >>= 7;
        let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}

fn write_i64_leb(out: &mut Vec<u8>, mut val: i64) {
    loop {
        let byte = (val & 0x7F) as u8;
        val >>= 7;
        let done = (val == 0 && (byte & 0x40) == 0) || (val == -1 && (byte & 0x40) != 0);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
}

fn build_rt_alloc() -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 3);
    b.push(VALTYPE_I32);

    b.push(0x23);
    write_u32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 1);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(&mut b, -8);
    b.push(0x71);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 2);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 65535);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x76);
    b.push(0x22);
    write_u32_leb(&mut b, 3);

    b.push(0x3F);
    b.push(0x00);
    b.push(0x4B);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x3F);
    b.push(0x00);
    b.push(0x6B);
    b.push(0x40);
    b.push(0x00);
    b.push(0x1A);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x24);
    write_u32_leb(&mut b, 0);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x0B);
    b
}

fn build_rt_drop_reuse() -> Vec<u8> {
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);

    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x22);
    write_u32_leb(&mut b, 2);

    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x46);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // Do not decrement immortal rc (i32::MAX)
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, i32::MAX);
    b.push(0x47); // i32.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6B);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);

    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0B);
    b
}

fn build_rt_rc_adjust(is_dup: bool) -> Vec<u8> {
    // param 0: src (i64) -> ()
    // local 1: ptr (i32), local 2: rc (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, DATA_BASE);
    b.push(0x49); // i32.lt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 7);
    b.push(0x71); // i32.and
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x6A);
    b.push(0x3F);
    b.push(0x00); // memory.size
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x74); // i32.shl
    b.push(0x4B); // i32.gt_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x4C); // i32.le_s
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, i32::MAX);
    b.push(0x46); // i32.eq
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(if is_dup { 0x6A } else { 0x6B });
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b
}

fn build_rt_append(rt: RtFns) -> Vec<u8> {
    // param 0: lhs (i64), param 1: rhs (i64) -> i64
    // local 2: lp (i32), local 3: rp (i32), local 4: len1 (i32), local 5: len2 (i32),
    // local 6: out (i32), local 7: i (i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 6);
    b.push(VALTYPE_I32);

    // lp = i32.wrap(lhs), rp = i32.wrap(rhs)
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x45); // lp == 0 -> return rhs
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    // Check tag at lp+4
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x22);
    write_u32_leb(&mut b, 4); // reuse local 4 briefly as tag
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x46); // tag == TAG_STRING
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    // String append: len1 = [lp+8], len2 = (rp != 0 ? [rp+8] : 0)
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x04);
    b.push(0x7F); // returns i32
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x05);
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x21);
    write_u32_leb(&mut b, 5);

    // out = rt_alloc(16 + len1 + len2)
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 6);
    // header: rc=1, tag=TAG_STRING, len=len1+len2
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_STRING);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);

    // copy len1 bytes from lp+16 to out+16
    emit_byte_copy_loop(&mut b, 2, 6, 4, 16, 7);
    // copy len2 bytes from rp+16 to out+16+len1
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 4); // dst_base = out + len1
    emit_byte_copy_loop(&mut b, 3, 4, 5, 16, 7);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0xAD);
    b.push(0x0F); // return out
    b.push(0x0B); // end if TAG_STRING

    // List append: if tag == 0 (Nil) -> return rhs
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x45); // tag == 0
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    // Cons(hd, tl): new Cons(hd, rt_append(tl, rhs))
    b.push(0x41);
    write_i32_leb(&mut b, 32);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 6);
    // rc = 1, tag = 1, arity = 2
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    // field 0 = [lp+16]
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    // field 1 = rt_append([lp+24], rhs)
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, rt.append);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);

    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0xAD);
    b.push(0x0B);
    b
}

fn emit_byte_copy_loop(
    b: &mut Vec<u8>,
    src_local: u32,
    dst_local: u32,
    len_local: u32,
    offset: u32,
    idx_local: u32,
) {
    // i = 0
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x21);
    write_u32_leb(b, idx_local);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY); // block $done
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY); // loop $lp
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x20);
    write_u32_leb(b, len_local);
    b.push(0x4F); // i32.ge_u
    b.push(0x0D);
    write_u32_leb(b, 1); // br_if $done
    // dst[offset + i] = src[offset + i]
    b.push(0x20);
    write_u32_leb(b, dst_local);
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(b, src_local);
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x6A);
    b.push(0x2D); // i32.load8_u
    write_u32_leb(b, 0);
    write_u32_leb(b, offset);
    b.push(0x3A); // i32.store8
    write_u32_leb(b, 0);
    write_u32_leb(b, offset);
    // i += 1
    b.push(0x20);
    write_u32_leb(b, idx_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(b, idx_local);
    b.push(0x0C);
    write_u32_leb(b, 0); // br $lp
    b.push(0x0B); // end loop
    b.push(0x0B); // end block
}

fn build_rt_str_eq() -> Vec<u8> {
    // param 0: lhs (i64), param 1: rhs (i64) -> i64 (0 or 1)
    // local 2: lp, local 3: rp, local 4: len, local 5: i
    let mut b = Vec::new();
    write_u32_leb(&mut b, 1);
    write_u32_leb(&mut b, 4);
    b.push(VALTYPE_I32);

    // if lhs == rhs -> return 1
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x51); // i64.eq
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 3);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // len = [lp+8]; if [rp+8] != len -> return 0
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x22);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x47); // i32.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    // compare bytes
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x2D);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x6A);
    b.push(0x2D);
    write_u32_leb(&mut b, 0);
    write_u32_leb(&mut b, 16);
    b.push(0x47); // i32.ne
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x0F);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 5);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x0B);
    b
}

fn build_rt_apply1(has_table: bool, ty_adapter: u32, rt: RtFns) -> Vec<u8> {
    build_rt_apply1_impl(has_table, ty_adapter, rt, false)
}

fn build_rt_apply1_step(has_table: bool, ty_adapter: u32, rt: RtFns) -> Vec<u8> {
    build_rt_apply1_impl(has_table, ty_adapter, rt, true)
}

fn emit_wrap_tramp_done(b: &mut Vec<u8>, rt: RtFns, val_local: u32, ptr_local: u32) {
    // Allocate 24-byte TAG_TRAMP_DONE constructor holding val_local, leave i64 ptr on stack.
    b.push(0x41);
    write_i32_leb(b, 24);
    b.push(0x10);
    write_u32_leb(b, rt.alloc);
    b.push(0x22);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x36); // rc = 1
    write_u32_leb(b, 2);
    write_u32_leb(b, 0);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, TAG_TRAMP_DONE as i32);
    b.push(0x36); // tag = TAG_TRAMP_DONE
    write_u32_leb(b, 2);
    write_u32_leb(b, 4);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x36); // arity = 1
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x36); // ptr_mask = 0
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x20);
    write_u32_leb(b, val_local);
    b.push(0x37); // field 0 = val
    write_u32_leb(b, 3);
    write_u32_leb(b, 16);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0xAD); // i64.extend_i32_u
}

fn build_rt_apply1_impl(has_table: bool, ty_adapter: u32, rt: RtFns, is_step: bool) -> Vec<u8> {
    // param 0: clo (i64), param 1: arg (i64) -> i64
    // closure layout: [0: rc, 4: TAG_CLOSURE, 8: cap_count, 12: total_arity, 16: fn_id(i32), 20: step_fn_id(i32), 24+: caps(i64)]
    // locals: 2(ptr:i32), 3(cap_count:i32), 4(total_arity:i32), 5(new_ptr:i32), 6(i:i32), 7(step_or_done:i32), 8(tmp_val:i64)
    let mut b = Vec::new();
    if is_step {
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 6);
        b.push(VALTYPE_I32);
        write_u32_leb(&mut b, 1);
        b.push(VALTYPE_I64);
    } else {
        write_u32_leb(&mut b, 1);
        write_u32_leb(&mut b, 5);
        b.push(VALTYPE_I32);
    }

    if !has_table {
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        if is_step {
            b.push(0x21);
            write_u32_leb(&mut b, 8);
            emit_wrap_tramp_done(&mut b, rt, 8, 7);
        }
        b.push(0x0B);
        return b;
    }

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x45);
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    if is_step {
        b.push(0x21);
        write_u32_leb(&mut b, 8);
        emit_wrap_tramp_done(&mut b, rt, 8, 7);
    }
    b.push(0x0F);
    b.push(0x0B);

    // cap_count = [ptr+8], total_arity = [ptr+12]
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    // if cap_count + 1 >= total_arity -> call_indirect
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x4F); // i32.ge_u
    b.push(0x04);
    b.push(BLOCKTYPE_EMPTY);
    if is_step {
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 20); // step_fn_id
        b.push(0x22);
        write_u32_leb(&mut b, 7);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x4E); // i32.ge_s
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 7);
        b.push(0x11);
        write_u32_leb(&mut b, ty_adapter);
        write_u32_leb(&mut b, 0);
        b.push(0x0F);
        b.push(0x0B);

        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 16); // fn_id
        b.push(0x11);
        write_u32_leb(&mut b, ty_adapter);
        write_u32_leb(&mut b, 0);
        b.push(0x21);
        write_u32_leb(&mut b, 8);
        emit_wrap_tramp_done(&mut b, rt, 8, 7);
        b.push(0x0F);
    } else {
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 16); // fn_id
        b.push(0x11); // call_indirect
        write_u32_leb(&mut b, ty_adapter);
        write_u32_leb(&mut b, 0); // table 0
        b.push(0x0F);
    }
    b.push(0x0B);

    // Partial application: allocate new closure with cap_count + 1 captures
    b.push(0x41);
    write_i32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 5);
    // rc = 1, tag = TAG_CLOSURE, cap_count + 1, total_arity, fn_id, step_fn_id
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x41);
    write_i32_leb(&mut b, TAG_CLOSURE);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 12);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 16);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 16);
    // copy step_fn_id at offset 20
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 20);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 20);

    // copy cap_count i64 fields from ptr+24 to new_ptr+24
    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x4F);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 6);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x6A);
    b.push(0x21);
    write_u32_leb(&mut b, 6);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    // new_ptr[24 + cap_count*8] = arg
    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x41);
    write_i32_leb(&mut b, 8);
    b.push(0x6C);
    b.push(0x6A);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);

    b.push(0x20);
    write_u32_leb(&mut b, 5);
    b.push(0xAD);
    if is_step {
        b.push(0x21);
        write_u32_leb(&mut b, 8);
        emit_wrap_tramp_done(&mut b, rt, 8, 7);
    }
    b.push(0x0B);
    b
}

fn build_closure_adapter(target_fn_idx: u32, arity: usize) -> Vec<u8> {
    // param 0: clo_ptr (i32), param 1: last_arg (i64) -> i64
    let mut b = Vec::new();
    write_u32_leb(&mut b, 0); // 0 extra locals
    for i in 0..arity.saturating_sub(1) {
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x29); // i64.load
        write_u32_leb(&mut b, 3);
        write_u32_leb(&mut b, (24 + i * 8) as u32);
    }
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x10);
    write_u32_leb(&mut b, target_fn_idx);
    b.push(0x0B);
    b
}

fn build_rt_list_length() -> Vec<u8> {
    // param 0: xs (i64) -> i64
    // local 1: ptr (i32), local 2: count (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);
    b.push(0x42);
    write_i64_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, 2);

    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // if ptr == 0 || tag == 0 -> break
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    // count += 1; ptr = i32.wrap([ptr+24])
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x7C);
    b.push(0x21);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x0B);
    b
}

fn build_rt_list_reverse(rt: RtFns) -> Vec<u8> {
    // param 0: xs (i64) -> i64
    // local 1: ptr (i32), local 2: node (i32), local 3: acc (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I64);

    // acc = Nil (alloc tag 0, arity 0)
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);

    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x28);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x45);
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    // node = rt_alloc(32), rc=1, tag=1, arity=2, f0=[ptr+16], f1=acc
    b.push(0x41);
    write_i32_leb(&mut b, 32);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x29);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0xA7);
    b.push(0x21);
    write_u32_leb(&mut b, 1);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x0B);
    b
}

fn build_rt_list_range(rt: RtFns) -> Vec<u8> {
    // param 0: a (i64), param 1: b (i64) -> i64
    // local 2: node (i32), local 3: cur (i64), local 4: acc (i64)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 1);
    b.push(VALTYPE_I32);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I64);

    // acc = Nil
    b.push(0x41);
    write_i32_leb(&mut b, 16);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    // cur = b
    b.push(0x20);
    write_u32_leb(&mut b, 1);
    b.push(0x21);
    write_u32_leb(&mut b, 3);

    b.push(0x02);
    b.push(BLOCKTYPE_EMPTY);
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    // if cur < a -> break
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x20);
    write_u32_leb(&mut b, 0);
    b.push(0x53); // i64.lt_s
    b.push(0x0D);
    write_u32_leb(&mut b, 1);

    b.push(0x41);
    write_i32_leb(&mut b, 32);
    b.push(0x10);
    write_u32_leb(&mut b, rt.alloc);
    b.push(0x22);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 0);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 1);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 4);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x41);
    write_i32_leb(&mut b, 2);
    b.push(0x36);
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 8);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 16);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x37);
    write_u32_leb(&mut b, 3);
    write_u32_leb(&mut b, 24);
    b.push(0x20);
    write_u32_leb(&mut b, 2);
    b.push(0xAD);
    b.push(0x21);
    write_u32_leb(&mut b, 4);

    // cur -= 1
    b.push(0x20);
    write_u32_leb(&mut b, 3);
    b.push(0x42);
    write_i64_leb(&mut b, 1);
    b.push(0x7D);
    b.push(0x21);
    write_u32_leb(&mut b, 3);
    b.push(0x0C);
    write_u32_leb(&mut b, 0);
    b.push(0x0B);
    b.push(0x0B);

    b.push(0x20);
    write_u32_leb(&mut b, 4);
    b.push(0x0B);
    b
}

struct WasmEmitEnv<'a> {
    fn_indices: &'a BTreeMap<String, u32>,
    fn_arities: &'a BTreeMap<String, usize>,
    adapter_indices: &'a BTreeMap<String, u32>,
    fn_step_ids: &'a BTreeMap<String, i32>,
    string_addrs: &'a BTreeMap<String, i32>,
    rt: RtFns,
    tail_mode: TailCallMode,
}

struct EmitCtx<'a> {
    fn_indices: &'a BTreeMap<String, u32>,
    fn_arities: &'a BTreeMap<String, usize>,
    adapter_indices: &'a BTreeMap<String, u32>,
    fn_step_ids: &'a BTreeMap<String, i32>,
    string_addrs: &'a BTreeMap<String, i32>,
    rt: RtFns,
    tail_mode: TailCallMode,
    vreg_types: &'a [ValType],
    vreg_to_local: BTreeMap<VReg, u32>,
    pc_local: u32,
    tmp_i32_local: u32,
    tmp_i64_base: u32,
}

impl<'a> EmitCtx<'a> {
    fn local_of(&self, v: VReg) -> u32 {
        self.vreg_to_local[&v]
    }
}

fn build_ssa_func_body(func: &SsaFunc, env: &WasmEmitEnv<'_>) -> Result<Vec<u8>, LowerError> {
    let mut vreg_to_local = BTreeMap::new();
    let mut next_local = 0u32;
    for &p in &func.params {
        vreg_to_local.insert(p, next_local);
        next_local += 1;
    }
    let non_param_start = next_local;
    for r in 0..func.num_vregs {
        if let std::collections::btree_map::Entry::Vacant(e) = vreg_to_local.entry(r) {
            e.insert(next_local);
            next_local += 1;
        }
    }
    let extra_i64_temps = max_block_arg_count(func).max(2) as u32;
    let tmp_i64_base = next_local;
    next_local += extra_i64_temps;
    let i64_locals_count = next_local - non_param_start;

    let pc_local = next_local;
    let tmp_i32_local = next_local + 1;

    let ctx = EmitCtx {
        fn_indices: env.fn_indices,
        fn_arities: env.fn_arities,
        adapter_indices: env.adapter_indices,
        fn_step_ids: env.fn_step_ids,
        string_addrs: env.string_addrs,
        rt: env.rt,
        tail_mode: env.tail_mode,
        vreg_types: &func.vreg_types,
        vreg_to_local,
        pc_local,
        tmp_i32_local,
        tmp_i64_base,
    };

    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, i64_locals_count);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I32);

    if func.blocks.len() == 1 {
        for inst in &func.blocks[0].insts {
            emit_inst(&ctx, &mut b, inst)?;
        }
        emit_term(&ctx, &mut b, func, &func.blocks[0].term, None)?;
        b.push(0x0B);
        return Ok(b);
    }

    b.push(0x41);
    write_i32_leb(&mut b, 0);
    b.push(0x21);
    write_u32_leb(&mut b, ctx.pc_local);

    let n = func.blocks.len();
    b.push(0x03);
    b.push(BLOCKTYPE_EMPTY);
    for _ in 0..n {
        b.push(0x02);
        b.push(BLOCKTYPE_EMPTY);
    }
    b.push(0x20);
    write_u32_leb(&mut b, ctx.pc_local);
    b.push(0x0E);
    write_u32_leb(&mut b, n as u32);
    for idx in 0..n {
        write_u32_leb(&mut b, idx as u32);
    }
    write_u32_leb(&mut b, 0);

    for (bb_idx, bb) in func.blocks.iter().enumerate() {
        b.push(0x0B);
        for inst in &bb.insts {
            emit_inst(&ctx, &mut b, inst)?;
        }
        let loop_depth = (n - 1 - bb_idx) as u32;
        emit_term(&ctx, &mut b, func, &bb.term, Some(loop_depth))?;
    }
    b.push(0x0B);
    b.push(0x00);
    b.push(0x0B);
    Ok(b)
}

fn max_block_arg_count(func: &SsaFunc) -> usize {
    func.blocks
        .iter()
        .map(|b| b.params.len())
        .max()
        .unwrap_or(0)
}

fn emit_apply_closure_seq(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    dst: VReg,
    closure: VReg,
    args: &[VReg],
    last_is_step: bool,
) {
    if args.is_empty() {
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(closure));
        b.push(0x21);
        write_u32_leb(b, ctx.local_of(dst));
        return;
    }
    b.push(0x20);
    write_u32_leb(b, ctx.local_of(closure));
    let last = args.len() - 1;
    for (idx, a) in args.iter().enumerate() {
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(*a));
        b.push(0x10);
        write_u32_leb(
            b,
            if last_is_step && idx == last {
                ctx.rt.apply1_step
            } else {
                ctx.rt.apply1
            },
        );
    }
    b.push(0x21);
    write_u32_leb(b, ctx.local_of(dst));
}

fn emit_inst(ctx: &EmitCtx<'_>, b: &mut Vec<u8>, inst: &SsaInst) -> Result<(), LowerError> {
    match inst {
        SsaInst::ConstInt { dst, val } => {
            b.push(0x42);
            write_i64_leb(b, *val);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ConstBool { dst, val } => {
            b.push(0x42);
            write_i64_leb(b, i64::from(*val));
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ConstStr { dst, text } => {
            let addr = ctx.string_addrs[text];
            b.push(0x42);
            write_i64_leb(b, addr as i64);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::UnOp { dst, op, arg } => match op {
            PrimOp::Neg => {
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*arg));
                b.push(0x7D);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            _ => return Err(LowerError::new("unsupported unary op")),
        },
        SsaInst::BinOp { dst, op, lhs, rhs } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*lhs));
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*rhs));
            match op {
                PrimOp::Add => b.push(0x7C),
                PrimOp::Sub => b.push(0x7D),
                PrimOp::Mul => b.push(0x7E),
                PrimOp::Div => b.push(0x7F),
                PrimOp::Mod => b.push(0x81),
                PrimOp::Eq => {
                    b.push(0x51);
                    b.push(0xAC);
                }
                PrimOp::Ne => {
                    b.push(0x52);
                    b.push(0xAC);
                }
                PrimOp::Lt => {
                    b.push(0x53);
                    b.push(0xAC);
                }
                PrimOp::Gt => {
                    b.push(0x55);
                    b.push(0xAC);
                }
                PrimOp::Le => {
                    b.push(0x57);
                    b.push(0xAC);
                }
                PrimOp::Ge => {
                    b.push(0x59);
                    b.push(0xAC);
                }
                PrimOp::Append => {
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.append);
                }
                PrimOp::StrEq => {
                    b.push(0x10);
                    write_u32_leb(b, ctx.rt.str_eq);
                }
                PrimOp::Neg => return Err(LowerError::new("neg in binop")),
            }
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::Select {
            dst,
            cond,
            then_val,
            else_val,
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*then_val));
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*else_val));
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*cond));
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x52);
            b.push(0x1B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::AllocCon { dst, tag, fields } => {
            let byte_size = 16 + (fields.len() as i32) * 8;
            b.push(0x41);
            write_i32_leb(b, byte_size);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x21);
            write_u32_leb(b, ctx.tmp_i32_local);
            emit_init_con_fields(ctx, b, *tag, fields);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::DropReuse { dst_token, src, .. } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x10);
            write_u32_leb(b, ctx.rt.drop_reuse);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst_token));
        }
        SsaInst::AllocReuse {
            dst,
            token,
            tag,
            fields,
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*token));
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x52);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*token));
            b.push(0xA7);
            b.push(0x21);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x05);
            let byte_size = 16 + (fields.len() as i32) * 8;
            b.push(0x41);
            write_i32_leb(b, byte_size);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x21);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x0B);
            emit_init_con_fields(ctx, b, *tag, fields);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::Dup { src } => {
            if ctx.vreg_types.get(*src).copied() != Some(ValType::Scalar) {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*src));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.dup);
            }
        }
        SsaInst::Drop { src } => {
            if ctx.vreg_types.get(*src).copied() != Some(ValType::Scalar) {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*src));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.drop);
            }
        }
        SsaInst::LoadTag { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0xA7);
            b.push(0x28);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0xAC);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::LoadField { dst, src, index } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0xA7);
            b.push(0x29);
            write_u32_leb(b, 3);
            write_u32_leb(b, (16 + index * 8) as u32);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::StoreField {
            obj,
            byte_offset,
            val,
        } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*obj));
            b.push(0xA7);
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*val));
            b.push(0x37);
            write_u32_leb(b, 3);
            write_u32_leb(b, *byte_offset as u32);
        }
        SsaInst::MakeImmortal { obj } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*obj));
            b.push(0xA7);
            b.push(0x41);
            write_i32_leb(b, i32::MAX);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
        }
        SsaInst::Call { dst, func, args } => {
            let idx = *ctx
                .fn_indices
                .get(func)
                .ok_or_else(|| LowerError::new(format!("unknown function '{func}'")))?;
            for a in args {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a));
            }
            b.push(0x10);
            write_u32_leb(b, idx);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::MakeClosure {
            dst,
            func,
            captures,
        } => {
            let fn_id = *ctx
                .adapter_indices
                .get(func)
                .ok_or_else(|| LowerError::new(format!("unknown closure target '{func}'")))?;
            let total_arity = ctx.fn_arities[func] as i32;
            let byte_size = 24 + (captures.len() as i32) * 8;
            b.push(0x41);
            write_i32_leb(b, byte_size);
            b.push(0x10);
            write_u32_leb(b, ctx.rt.alloc);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            // rc=1, tag=TAG_CLOSURE, cap_count, total_arity, fn_id
            b.push(0x41);
            write_i32_leb(b, 1);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 0);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, TAG_CLOSURE);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 4);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, captures.len() as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 8);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, total_arity);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 12);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, fn_id as i32);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 16);
            let step_fn_id = ctx.fn_step_ids.get(func).copied().unwrap_or(-1);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x41);
            write_i32_leb(b, step_fn_id);
            b.push(0x36);
            write_u32_leb(b, 2);
            write_u32_leb(b, 20);
            for (idx, c) in captures.iter().enumerate() {
                b.push(0x20);
                write_u32_leb(b, ctx.tmp_i32_local);
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*c));
                b.push(0x37);
                write_u32_leb(b, 3);
                write_u32_leb(b, (24 + idx * 8) as u32);
            }
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0xAD);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ClosureFlags { dst, closure } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*closure));
            b.push(0xA7);
            b.push(0x22);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x45);
            b.push(0x04);
            b.push(VALTYPE_I64);
            b.push(0x42);
            write_i64_leb(b, -1);
            b.push(0x05);
            b.push(0x20);
            write_u32_leb(b, ctx.tmp_i32_local);
            b.push(0x28);
            write_u32_leb(b, 2);
            write_u32_leb(b, 20);
            b.push(0xAC); // i64.extend_i32_s
            b.push(0x0B);
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
        SsaInst::ApplyClosure { dst, closure, args } => {
            emit_apply_closure_seq(ctx, b, *dst, *closure, args, false);
        }
        SsaInst::ApplyClosureStep { dst, closure, args } => {
            emit_apply_closure_seq(ctx, b, *dst, *closure, args, true);
        }
        SsaInst::Builtin { dst, name, args } => match (name.as_str(), args.as_slice()) {
            ("List.length", [xs]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*xs));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_length);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("List.reverse", [xs]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*xs));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_reverse);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("List.range", [a0, a1]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a0));
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a1));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_range);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("List.isEmpty", [xs]) => {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*xs));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.list_length);
                b.push(0x50); // i64.eqz
                b.push(0xAC); // i64.extend_i32_s
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            ("String.length", [s]) => {
                // [ptr + 8] as i64
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*s));
                b.push(0xA7);
                b.push(0x28);
                write_u32_leb(b, 2);
                write_u32_leb(b, 8);
                b.push(0xAD);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
            _ => {
                // Stub for host/golem-doc IR builtins (returns 0)
                b.push(0x42);
                write_i64_leb(b, 0);
                b.push(0x21);
                write_u32_leb(b, ctx.local_of(*dst));
            }
        },
        SsaInst::Copy { dst, src } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*src));
            b.push(0x21);
            write_u32_leb(b, ctx.local_of(*dst));
        }
    }
    Ok(())
}

fn emit_init_con_fields(ctx: &EmitCtx<'_>, b: &mut Vec<u8>, tag: u32, fields: &[VReg]) {
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0);
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, tag as i32);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 4);
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, fields.len() as i32);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 8);
    let mut ptr_mask: u32 = 0;
    if tag != TAG_TRAMP_MORE && tag != TAG_TRAMP_DONE && tag != TAG_TRAMP_PACK {
        for (idx, f) in fields.iter().enumerate() {
            if idx < 32 && ctx.vreg_types.get(*f).copied() == Some(ValType::HeapPtr) {
                ptr_mask |= 1u32 << idx;
            }
        }
    }
    b.push(0x20);
    write_u32_leb(b, ctx.tmp_i32_local);
    b.push(0x41);
    write_i32_leb(b, ptr_mask as i32);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 12);
    for (idx, f) in fields.iter().enumerate() {
        b.push(0x20);
        write_u32_leb(b, ctx.tmp_i32_local);
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(*f));
        b.push(0x37);
        write_u32_leb(b, 3);
        write_u32_leb(b, (16 + idx * 8) as u32);
    }
}

fn emit_term(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    func: &SsaFunc,
    term: &SsaTerm,
    loop_depth: Option<u32>,
) -> Result<(), LowerError> {
    match term {
        SsaTerm::Return { val } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*val));
            b.push(0x0F);
        }
        SsaTerm::TailCall { func: callee, args } => {
            let idx = *ctx
                .fn_indices
                .get(callee)
                .ok_or_else(|| LowerError::new(format!("unknown tail callee '{callee}'")))?;
            for a in args {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a));
            }
            match ctx.tail_mode {
                TailCallMode::ReturnCall => {
                    b.push(0x12);
                    write_u32_leb(b, idx);
                }
                TailCallMode::PlainCall => {
                    b.push(0x10);
                    write_u32_leb(b, idx);
                    b.push(0x0F);
                }
            }
        }
        SsaTerm::TailApplyClosure { closure, args } => {
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*closure));
            for a in args {
                b.push(0x20);
                write_u32_leb(b, ctx.local_of(*a));
                b.push(0x10);
                write_u32_leb(b, ctx.rt.apply1);
            }
            b.push(0x0F);
        }
        SsaTerm::Br { target, args } => {
            let depth = loop_depth.ok_or_else(|| LowerError::new("Br in single-block fn"))?;
            emit_branch_assign(ctx, b, func, *target, args);
            b.push(0x0C);
            write_u32_leb(b, depth);
        }
        SsaTerm::CondBr {
            cond,
            then_target,
            then_args,
            else_target,
            else_args,
        } => {
            let depth = loop_depth.ok_or_else(|| LowerError::new("CondBr in single-block fn"))?;
            b.push(0x20);
            write_u32_leb(b, ctx.local_of(*cond));
            b.push(0x42);
            write_i64_leb(b, 0);
            b.push(0x52);
            b.push(0x04);
            b.push(BLOCKTYPE_EMPTY);
            emit_branch_assign(ctx, b, func, *then_target, then_args);
            b.push(0x05);
            emit_branch_assign(ctx, b, func, *else_target, else_args);
            b.push(0x0B);
            b.push(0x0C);
            write_u32_leb(b, depth);
        }
        SsaTerm::Trap => {
            b.push(0x00);
        }
    }
    Ok(())
}

fn emit_branch_assign(
    ctx: &EmitCtx<'_>,
    b: &mut Vec<u8>,
    func: &SsaFunc,
    target: BlockId,
    args: &[VReg],
) {
    let target_params = &func.blocks[target].params;
    for (i, a) in args.iter().enumerate() {
        b.push(0x20);
        write_u32_leb(b, ctx.local_of(*a));
        b.push(0x21);
        write_u32_leb(b, ctx.tmp_i64_base + i as u32);
    }
    for (i, param) in target_params.iter().enumerate() {
        b.push(0x20);
        write_u32_leb(b, ctx.tmp_i64_base + i as u32);
        b.push(0x21);
        write_u32_leb(b, ctx.local_of(*param));
    }
    b.push(0x41);
    write_i32_leb(b, target as i32);
    b.push(0x21);
    write_u32_leb(b, ctx.pc_local);
}

enum EntrySink {
    WasiP1 {
        fd_write: u32,
        proc_exit: u32,
    },
    Component {
        get_stdout: u32,
        write_flush: u32,
        drop_stream: u32,
    },
}

fn build_wasip1_start(main_fn: Option<u32>) -> Vec<u8> {
    build_entry_func(
        main_fn,
        EntrySink::WasiP1 {
            fd_write: 0,
            proc_exit: 1,
        },
    )
}

fn build_wasip2_run(main_fn: Option<u32>) -> Vec<u8> {
    build_entry_func(
        main_fn,
        EntrySink::Component {
            get_stdout: 0,
            write_flush: 1,
            drop_stream: 2,
        },
    )
}

fn build_entry_func(main_fn: Option<u32>, sink: EntrySink) -> Vec<u8> {
    // locals: 0=val(i64), 1=u(i64), 2=ptr(i32), 3=len(i32), 4=is_neg(i32), 5=pos(i32), 6=stream(i32)
    let mut b = Vec::new();
    write_u32_leb(&mut b, 2);
    write_u32_leb(&mut b, 2);
    b.push(VALTYPE_I64);
    write_u32_leb(&mut b, 5);
    b.push(VALTYPE_I32);

    if let Some(main_idx) = main_fn {
        if let EntrySink::Component { get_stdout, .. } = sink {
            b.push(0x10);
            write_u32_leb(&mut b, get_stdout);
            b.push(0x21);
            write_u32_leb(&mut b, 6);
        }

        b.push(0x10);
        write_u32_leb(&mut b, main_idx);
        b.push(0x21);
        write_u32_leb(&mut b, 0);

        // Check whether val is an aligned heap TAG_STRING pointer.
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x42);
        write_i64_leb(&mut b, DATA_BASE as i64);
        b.push(0x59); // i64.ge_s
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x42);
        write_i64_leb(&mut b, i32::MAX as i64);
        b.push(0x57); // i64.le_s
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0xA7);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 12);
        b.push(0x6A);
        b.push(0x23);
        write_u32_leb(&mut b, 0); // global.get $heap_ptr
        b.push(0x4D); // i32.le_u
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 7);
        b.push(0x71);
        b.push(0x45);
        b.push(0x04);
        b.push(VALTYPE_I32);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 4);
        b.push(0x41);
        write_i32_leb(&mut b, TAG_STRING);
        b.push(0x46); // i32.eq
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x05);
        b.push(0x41);
        write_i32_leb(&mut b, 0);
        b.push(0x0B);

        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        // String branch: ptr = local[2] + 16, len = [local[2] + 8], mem[63] = '\n'
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0xA7);
        b.push(0x22);
        write_u32_leb(&mut b, 2);
        b.push(0x28);
        write_u32_leb(&mut b, 2);
        write_u32_leb(&mut b, 8);
        b.push(0x21);
        write_u32_leb(&mut b, 3);
        b.push(0x20);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 16);
        b.push(0x6A);
        b.push(0x21);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 63);
        b.push(0x41);
        write_i32_leb(&mut b, 10);
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);
        match sink {
            EntrySink::WasiP1 { fd_write, .. } => {
                emit_store_i32(&mut b, 0, 2);
                emit_store_i32(&mut b, 4, 3);
                b.push(0x41);
                write_i32_leb(&mut b, 8);
                b.push(0x41);
                write_i32_leb(&mut b, 63);
                b.push(0x36);
                write_u32_leb(&mut b, 2);
                write_u32_leb(&mut b, 0);
                b.push(0x41);
                write_i32_leb(&mut b, 12);
                b.push(0x41);
                write_i32_leb(&mut b, 1);
                b.push(0x36);
                write_u32_leb(&mut b, 2);
                write_u32_leb(&mut b, 0);
                emit_fd_write_call(&mut b, fd_write, 2);
            }
            EntrySink::Component { write_flush, .. } => {
                b.push(0x20);
                write_u32_leb(&mut b, 3);
                b.push(0x41);
                write_i32_leb(&mut b, 0);
                b.push(0x4A); // i32.gt_s
                b.push(0x04);
                b.push(BLOCKTYPE_EMPTY);
                emit_p2_write_flush(&mut b, write_flush, 6, 2, 3);
                b.push(0x0B);
                b.push(0x20);
                write_u32_leb(&mut b, 6);
                b.push(0x41);
                write_i32_leb(&mut b, 63);
                b.push(0x41);
                write_i32_leb(&mut b, 1);
                b.push(0x41);
                write_i32_leb(&mut b, 0);
                b.push(0x10);
                write_u32_leb(&mut b, write_flush);
            }
        }
        b.push(0x05);
        // Integer decimal branch: mem[127] = '\n', write digits backwards from 127
        b.push(0x41);
        write_i32_leb(&mut b, 127);
        b.push(0x41);
        write_i32_leb(&mut b, 10);
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);
        b.push(0x41);
        write_i32_leb(&mut b, 127);
        b.push(0x21);
        write_u32_leb(&mut b, 5);

        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x53); // i64.lt_s
        b.push(0x22);
        write_u32_leb(&mut b, 4);
        b.push(0x04);
        b.push(VALTYPE_I64);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x7D); // i64.sub
        b.push(0x05);
        b.push(0x20);
        write_u32_leb(&mut b, 0);
        b.push(0x0B);
        b.push(0x21);
        write_u32_leb(&mut b, 1);

        b.push(0x03);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6B);
        b.push(0x22);
        write_u32_leb(&mut b, 5);
        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 10);
        b.push(0x82); // i64.rem_u
        b.push(0xA7);
        b.push(0x41);
        write_i32_leb(&mut b, 48);
        b.push(0x6A);
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);

        b.push(0x20);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 10);
        b.push(0x80); // i64.div_u
        b.push(0x22);
        write_u32_leb(&mut b, 1);
        b.push(0x42);
        write_i64_leb(&mut b, 0);
        b.push(0x52); // i64.ne
        b.push(0x0D);
        write_u32_leb(&mut b, 0);
        b.push(0x0B);

        b.push(0x20);
        write_u32_leb(&mut b, 4);
        b.push(0x04);
        b.push(BLOCKTYPE_EMPTY);
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x41);
        write_i32_leb(&mut b, 1);
        b.push(0x6B);
        b.push(0x22);
        write_u32_leb(&mut b, 5);
        b.push(0x41);
        write_i32_leb(&mut b, 45); // '-'
        b.push(0x3A);
        write_u32_leb(&mut b, 0);
        write_u32_leb(&mut b, 0);
        b.push(0x0B);

        // ptr = pos, len = 128 - pos
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x21);
        write_u32_leb(&mut b, 2);
        b.push(0x41);
        write_i32_leb(&mut b, 128);
        b.push(0x20);
        write_u32_leb(&mut b, 5);
        b.push(0x6B);
        b.push(0x21);
        write_u32_leb(&mut b, 3);

        match sink {
            EntrySink::WasiP1 { fd_write, .. } => {
                emit_store_i32(&mut b, 0, 2);
                emit_store_i32(&mut b, 4, 3);
                emit_fd_write_call(&mut b, fd_write, 1);
            }
            EntrySink::Component { write_flush, .. } => {
                emit_p2_write_flush(&mut b, write_flush, 6, 2, 3);
            }
        }
        b.push(0x0B);

        if let EntrySink::Component { drop_stream, .. } = sink {
            b.push(0x20);
            write_u32_leb(&mut b, 6);
            b.push(0x10);
            write_u32_leb(&mut b, drop_stream);
        }
    }

    match sink {
        EntrySink::WasiP1 { proc_exit, .. } => {
            b.push(0x41);
            write_i32_leb(&mut b, 0);
            b.push(0x10);
            write_u32_leb(&mut b, proc_exit);
        }
        EntrySink::Component { .. } => {
            b.push(0x41);
            write_i32_leb(&mut b, 0);
        }
    }
    b.push(0x0B);
    b
}

fn emit_store_i32(b: &mut Vec<u8>, addr: i32, local_idx: u32) {
    b.push(0x41);
    write_i32_leb(b, addr);
    b.push(0x20);
    write_u32_leb(b, local_idx);
    b.push(0x36);
    write_u32_leb(b, 2);
    write_u32_leb(b, 0);
}

fn emit_fd_write_call(b: &mut Vec<u8>, fd_write: u32, iov_count: i32) {
    b.push(0x41);
    write_i32_leb(b, 1);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x41);
    write_i32_leb(b, iov_count);
    b.push(0x41);
    write_i32_leb(b, 16);
    b.push(0x10);
    write_u32_leb(b, fd_write);
    b.push(0x1A); // drop
}

fn emit_p2_write_flush(
    b: &mut Vec<u8>,
    write_flush: u32,
    stream_local: u32,
    ptr_local: u32,
    len_local: u32,
) {
    b.push(0x20);
    write_u32_leb(b, stream_local);
    b.push(0x20);
    write_u32_leb(b, ptr_local);
    b.push(0x20);
    write_u32_leb(b, len_local);
    b.push(0x41);
    write_i32_leb(b, 0);
    b.push(0x10);
    write_u32_leb(b, write_flush);
}
