#![no_main]

use arbitrary::Arbitrary;
use libfuzzer_sys::fuzz_target;
use mimoid::c_abi::{
    MimoidCompileOptions, MimoidCompileResult, mimoid_compile_mcore, mimoid_free_result,
    mimoid_version,
};
use std::ffi::{CStr, CString};
use std::ptr;

#[derive(Debug, Arbitrary)]
struct FuzzCAbiInput {
    target: u32,
    emit: u32,
    optimize: u32,
    metering: u32,
    step_limit: i64,
    depth_limit: u32,
    heap_limit: u64,
    trap_mode: u32,
    host_dispatch: u32,
    host_import_module: Option<String>,
    symbol_prefix: Option<String>,
    pass_null_opts: bool,
    pass_null_ptr_when_empty: bool,
    mcore_bytes: Vec<u8>,
}

fn to_nul_free_cstr(opt: Option<&str>) -> Option<CString> {
    opt.map(|s| {
        let clean: String = s.chars().filter(|&c| c != '\0').collect();
        CString::new(clean).unwrap_or_default()
    })
}

fuzz_target!(|input: FuzzCAbiInput| {
    let ver_ptr = mimoid_version();
    assert!(!ver_ptr.is_null());
    let ver = unsafe { CStr::from_ptr(ver_ptr) };
    assert!(!ver.to_bytes().is_empty());

    let host_mod_cstr = to_nul_free_cstr(input.host_import_module.as_deref());
    let sym_prefix_cstr = to_nul_free_cstr(input.symbol_prefix.as_deref());

    let c_opts = MimoidCompileOptions {
        target: input.target,
        emit: input.emit,
        optimize: input.optimize,
        metering: input.metering,
        step_limit: input.step_limit,
        depth_limit: input.depth_limit,
        heap_limit: input.heap_limit,
        trap_mode: input.trap_mode,
        host_dispatch: input.host_dispatch,
        host_import_module: host_mod_cstr.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
        symbol_prefix: sym_prefix_cstr.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
    };

    let opts_ptr = if input.pass_null_opts {
        ptr::null()
    } else {
        &raw const c_opts
    };

    let (mcore_ptr, mcore_len) = if input.mcore_bytes.is_empty() && input.pass_null_ptr_when_empty {
        (ptr::null(), 0)
    } else {
        (input.mcore_bytes.as_ptr(), input.mcore_bytes.len())
    };

    let mut result = MimoidCompileResult {
        status: -1,
        error_kind: 0,
        artifact_ptr: ptr::null_mut(),
        artifact_len: 0,
        abi_ptr: ptr::null_mut(),
        abi_len: 0,
        error_msg: ptr::null_mut(),
    };

    let rc = unsafe { mimoid_compile_mcore(mcore_ptr, mcore_len, opts_ptr, &raw mut result) };
    assert_eq!(rc, result.status);
    if result.status == 0 {
        assert!(result.error_msg.is_null());
        assert_eq!(result.error_kind, 0);
        if result.artifact_len > 0 {
            assert!(!result.artifact_ptr.is_null());
        }
    } else {
        assert_eq!(result.status, 1);
        assert!(result.artifact_ptr.is_null());
        assert!(result.abi_ptr.is_null());
        assert!(!result.error_msg.is_null());
    }

    unsafe { mimoid_free_result(&raw mut result) };
    assert!(result.artifact_ptr.is_null());
    assert!(result.abi_ptr.is_null());
    assert!(result.error_msg.is_null());
});
