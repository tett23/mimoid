//! Zero-dependency C ABI entrypoints for embedding `mimoid` into non-Rust hosts.

use crate::{
    CompileError, CompileErrorKind, CompileOptions, EmitKind, HostDispatchMode, MeteringMode,
    ResourceLimits, TargetTriple, TrapMode, compile_mcore_binary,
};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::ptr;
use std::slice;

static VERSION_CSTR: &[u8] = concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes();

#[repr(C)]
pub struct MimoidCompileOptions {
    pub target: u32,
    pub emit: u32,
    pub optimize: u32,
    pub metering: u32,
    pub step_limit: i64,
    pub depth_limit: u32,
    pub heap_limit: u64,
    pub trap_mode: u32,
    pub host_dispatch: u32,
    pub host_import_module: *const c_char,
    pub symbol_prefix: *const c_char,
}

#[repr(C)]
pub struct MimoidCompileResult {
    pub status: i32,
    pub error_kind: u32,
    pub artifact_ptr: *mut u8,
    pub artifact_len: usize,
    pub abi_ptr: *mut u8,
    pub abi_len: usize,
    pub error_msg: *mut c_char,
}

#[unsafe(no_mangle)]
pub extern "C" fn mimoid_version() -> *const c_char {
    VERSION_CSTR.as_ptr().cast::<c_char>()
}

const fn error_kind_code(kind: CompileErrorKind) -> u32 {
    match kind {
        CompileErrorKind::Decode => 1,
        CompileErrorKind::Validation => 2,
        CompileErrorKind::UnhandledEffect => 3,
        CompileErrorKind::Lowering => 4,
        CompileErrorKind::Backend => 5,
        CompileErrorKind::Unsupported => 6,
    }
}

fn cstr_opt(ptr: *const c_char) -> Result<Option<String>, CompileError> {
    if ptr.is_null() {
        return Ok(None);
    }
    // SAFETY: Caller passes a valid NUL-terminated C string when non-null.
    let c = unsafe { CStr::from_ptr(ptr) };
    c.to_str()
        .map(|s| Some(s.to_owned()))
        .map_err(|e| CompileError::new(CompileErrorKind::Validation, format!("invalid UTF-8: {e}")))
}

fn decode_c_options(raw: Option<&MimoidCompileOptions>) -> Result<CompileOptions, CompileError> {
    let mut opts = CompileOptions::for_embedding();
    let Some(r) = raw else {
        return Ok(opts);
    };
    opts.target = match r.target {
        0 => TargetTriple::Wasm32UnknownUnknown,
        1 => TargetTriple::Wasm32Wasip1,
        2 => TargetTriple::Wasm32Wasip2,
        3 => TargetTriple::Aarch64AppleDarwin,
        4 => TargetTriple::Aarch64UnknownLinuxGnu,
        5 => TargetTriple::X86_64UnknownLinuxGnu,
        6 => TargetTriple::X86_64UnknownLinuxMusl,
        7 => TargetTriple::X86_64PcWindowsGnu,
        8 => TargetTriple::X86_64PcWindowsMsvc,
        other => {
            return Err(CompileError::new(
                CompileErrorKind::Validation,
                format!("unknown MimoidTarget code {other}"),
            ));
        }
    };
    opts.emit = match r.emit {
        0 => EmitKind::Auto,
        1 => EmitKind::Exe,
        2 => EmitKind::Obj,
        3 => EmitKind::StaticLib,
        4 => EmitKind::SharedLib,
        other => {
            return Err(CompileError::new(
                CompileErrorKind::Validation,
                format!("unknown MimoidEmitKind code {other}"),
            ));
        }
    };
    opts.optimize = r.optimize != 0;
    let metering = match r.metering {
        0 => MeteringMode::Disabled,
        1 => MeteringMode::Aggregated,
        2 => MeteringMode::Exact,
        other => {
            return Err(CompileError::new(
                CompileErrorKind::Validation,
                format!("unknown MimoidMeteringMode code {other}"),
            ));
        }
    };
    let trap_mode = match r.trap_mode {
        0 => TrapMode::WasmTrap,
        1 => TrapMode::StructuredError,
        other => {
            return Err(CompileError::new(
                CompileErrorKind::Validation,
                format!("unknown MimoidTrapMode code {other}"),
            ));
        }
    };
    opts.host_dispatch = match r.host_dispatch {
        0 => HostDispatchMode::ContextTable,
        1 => HostDispatchMode::DirectExtern,
        other => {
            return Err(CompileError::new(
                CompileErrorKind::Validation,
                format!("unknown MimoidHostDispatchMode code {other}"),
            ));
        }
    };
    opts.limits = ResourceLimits {
        metering,
        default_step_limit: if r.step_limit > 0 {
            r.step_limit
        } else {
            100_000_000
        },
        default_depth_limit: r.depth_limit,
        heap_limit_bytes: if r.heap_limit > 0 {
            Some(r.heap_limit)
        } else {
            None
        },
        trap_mode,
    };
    if let Some(m) = cstr_opt(r.host_import_module)? {
        opts.host_import_module = m;
    }
    opts.symbol_prefix = cstr_opt(r.symbol_prefix)?;
    Ok(opts)
}

fn vec_to_raw_parts(bytes: Vec<u8>) -> (*mut u8, usize) {
    let mut boxed = bytes.into_boxed_slice();
    let len = boxed.len();
    let ptr = boxed.as_mut_ptr();
    std::mem::forget(boxed);
    (ptr, len)
}

fn write_error(out: &mut MimoidCompileResult, err: CompileError) -> i32 {
    out.status = 1;
    out.error_kind = error_kind_code(err.kind);
    out.artifact_ptr = ptr::null_mut();
    out.artifact_len = 0;
    out.abi_ptr = ptr::null_mut();
    out.abi_len = 0;
    let sanitized = err.message.replace('\0', " ");
    let cstr = CString::new(sanitized).unwrap_or_else(|_| CString::new("compile error").unwrap());
    out.error_msg = cstr.into_raw();
    1
}

/// Compiles `MCOR` binary bytes into a target artifact and returns ownership via `out`.
///
/// # Safety
/// `out` must be a valid non-null writable pointer, and if `mcore_len > 0`, `mcore_ptr` must
/// point to `mcore_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mimoid_compile_mcore(
    mcore_ptr: *const u8,
    mcore_len: usize,
    opts: *const MimoidCompileOptions,
    out: *mut MimoidCompileResult,
) -> i32 {
    let Some(out_ref) = (unsafe { out.as_mut() }) else {
        return -1;
    };
    *out_ref = MimoidCompileResult {
        status: 0,
        error_kind: 0,
        artifact_ptr: ptr::null_mut(),
        artifact_len: 0,
        abi_ptr: ptr::null_mut(),
        abi_len: 0,
        error_msg: ptr::null_mut(),
    };
    if mcore_len > 0 && mcore_ptr.is_null() {
        return write_error(
            out_ref,
            CompileError::new(
                CompileErrorKind::Validation,
                "mcore_ptr must not be null when mcore_len > 0",
            ),
        );
    }
    let bytes = if mcore_len == 0 {
        &[][..]
    } else {
        unsafe { slice::from_raw_parts(mcore_ptr, mcore_len) }
    };
    let raw_opts = unsafe { opts.as_ref() };
    let parsed_opts = match decode_c_options(raw_opts) {
        Ok(o) => o,
        Err(e) => return write_error(out_ref, e),
    };
    match compile_mcore_binary(bytes, &parsed_opts) {
        Ok(compiled) => {
            let (aptr, alen) = vec_to_raw_parts(compiled.artifact);
            let (bptr, blen) = vec_to_raw_parts(compiled.abi.to_custom_section_bytes());
            out_ref.status = 0;
            out_ref.error_kind = 0;
            out_ref.artifact_ptr = aptr;
            out_ref.artifact_len = alen;
            out_ref.abi_ptr = bptr;
            out_ref.abi_len = blen;
            out_ref.error_msg = ptr::null_mut();
            0
        }
        Err(err) => write_error(out_ref, err),
    }
}

/// Frees buffers allocated by `mimoid_compile_mcore`.
///
/// # Safety
/// `out` must be either null or a pointer previously populated by `mimoid_compile_mcore`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mimoid_free_result(out: *mut MimoidCompileResult) {
    let Some(r) = (unsafe { out.as_mut() }) else {
        return;
    };
    if !r.artifact_ptr.is_null() {
        let s = unsafe { slice::from_raw_parts_mut(r.artifact_ptr, r.artifact_len) };
        drop(unsafe { Box::from_raw(s) });
        r.artifact_ptr = ptr::null_mut();
        r.artifact_len = 0;
    }
    if !r.abi_ptr.is_null() {
        let s = unsafe { slice::from_raw_parts_mut(r.abi_ptr, r.abi_len) };
        drop(unsafe { Box::from_raw(s) });
        r.abi_ptr = ptr::null_mut();
        r.abi_len = 0;
    }
    if !r.error_msg.is_null() {
        drop(unsafe { CString::from_raw(r.error_msg) });
        r.error_msg = ptr::null_mut();
    }
}
