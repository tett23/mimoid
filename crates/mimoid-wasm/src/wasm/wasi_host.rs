//! `rt_` host effects written with the functions of WASI Preview 1 (ADR 0196).

use super::*;
use mimoid_ir::options::DEFAULT_HOST_IMPORT_MODULE;

/// Results of the effects (ADR 0196). `RC_UNSUPPORTED` is also that of an effect that this
/// environment does not have, and of any other failure.
const RC_NOT_FOUND: i64 = -1;
const RC_PERMISSION: i64 = -2;
const RC_UNSUPPORTED: i64 = -3;
const RC_EXISTS: i64 = -4;
const RC_BUSY: i64 = -5;
const RC_FULL: i64 = -6;
const RC_WRONG_TYPE: i64 = -7;
const RC_VANISHED: i64 = -8;
const RC_CLOSED: i64 = -9;
const RC_WRONG_WAY: i64 = -10;
const RC_EOF: i64 = -11;

const ERRNO_BADF: i32 = 8;
const ERRNO_INTR: i32 = 27;
/// The numbers of WASI and the results that they give.
const ERRNOS: &[(i32, i64)] = &[
    (2, RC_PERMISSION),  // acces
    (63, RC_PERMISSION), // perm
    (8, RC_CLOSED),      // badf
    (51, RC_FULL),       // nospc
    (64, RC_VANISHED),   // pipe
];
/// The numbers of WASI for opening and closing files under a preopen (ADR 0382).
const HOPEN_ERRNOS: &[(i32, i64)] = &[
    (2, RC_PERMISSION),  // acces
    (8, RC_CLOSED),      // badf
    (10, RC_BUSY),       // busy
    (20, RC_EXISTS),     // exist
    (31, RC_WRONG_TYPE), // isdir
    (32, RC_PERMISSION), // loop
    (33, RC_FULL),       // mfile
    (41, RC_FULL),       // nfile
    (44, RC_NOT_FOUND),  // noent
    (48, RC_FULL),       // nomem
    (51, RC_FULL),       // nospc
    (54, RC_WRONG_TYPE), // notdir
    (60, RC_NOT_FOUND),  // nxio
    (63, RC_PERMISSION), // perm
    (64, RC_VANISHED),   // pipe
    (69, RC_PERMISSION), // rofs
    (74, RC_BUSY),       // txtbsy
    (76, RC_PERMISSION), // notcapable
];

/// WASI rights required for read-only file opening and directory rejection (ADR 0382).
const RIGHT_FD_READ: i64 = 1 << 1;
const RIGHT_FD_FILESTAT_GET: i64 = 1 << 21;
/// WASI `filetype` values from `fd_filestat_get`.
const FILETYPE_DIRECTORY: i32 = 3;
const FILETYPE_SYMLINK: i32 = 7;
/// Maximum number of non-reused guest file handle slots (8 bytes each = 8 MiB).
const MAX_HANDLES: i32 = 1 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WasiHostFn {
    PutStr,
    HPutBytes,
    HGetSomeInto,
    HOpen,
    HClose,
    HCheck,
    HWait,
    MonotonicNow,
    RealtimeNow,
    HandleEncoding,
    HandleSetEncoding,
    ArgInto,
    EnvInto,
    /// Sleeps for a number of microseconds (ADR 0216).
    ThreadDelay,
    /// Files are not supported: the function returns `RC_UNSUPPORTED`.
    Unsupported,
}

/// The effect named `name`, with its number of arguments.
fn wasi_host_fn(name: &str) -> Option<(WasiHostFn, usize)> {
    Some(match name {
        "rt_putstr" => (WasiHostFn::PutStr, 1),
        "rt_hput_bytes" => (WasiHostFn::HPutBytes, 3),
        "rt_hget_some_into" => (WasiHostFn::HGetSomeInto, 3),
        "rt_hopen" => (WasiHostFn::HOpen, 2),
        "rt_hclose" => (WasiHostFn::HClose, 1),
        "rt_hcheck" => (WasiHostFn::HCheck, 2),
        "rt_hwait" => (WasiHostFn::HWait, 2),
        "rt_monotonic_now" => (WasiHostFn::MonotonicNow, 0),
        "rt_realtime_now" => (WasiHostFn::RealtimeNow, 0),
        "rt_handle_encoding" => (WasiHostFn::HandleEncoding, 1),
        "rt_handle_set_encoding" => (WasiHostFn::HandleSetEncoding, 2),
        "rt_arg_into" => (WasiHostFn::ArgInto, 3),
        "rt_env_into" => (WasiHostFn::EnvInto, 3),
        "rt_thread_delay" => (WasiHostFn::ThreadDelay, 1),
        "rt_does_file_exist" | "rt_path_is_symlink" | "rt_file_size" | "rt_path_unlink"
        | "rt_path_rmdir" | "rt_chdir" => (WasiHostFn::Unsupported, 1),
        "rt_path_access" | "rt_path_mkdir" | "rt_koka_ensure_dir" | "rt_path_rename"
        | "rt_path_chmod" | "rt_path_symlink" | "rt_path_copy" | "rt_cwd_into" | "rt_home_into" => {
            (WasiHostFn::Unsupported, 2)
        }
        "rt_read_file_into" | "rt_path_stat" | "rt_dir_into" | "rt_readlink_into"
        | "rt_realpath_into" => (WasiHostFn::Unsupported, 3),
        _ => return None,
    })
}

const I32: u8 = VALTYPE_I32;
const I64: u8 = VALTYPE_I64;

/// The functions of WASI with their parameter types (all return `i32`), and the effects that use
/// them.
const WASI_IMPORTS: &[(&str, &[u8], &[WasiHostFn])] = &[
    (
        "clock_time_get",
        &[I32, I64, I32],
        &[WasiHostFn::MonotonicNow, WasiHostFn::RealtimeNow],
    ),
    (
        "fd_read",
        &[I32, I32, I32, I32],
        &[WasiHostFn::HGetSomeInto, WasiHostFn::HWait],
    ),
    (
        "poll_oneoff",
        &[I32, I32, I32, I32],
        &[WasiHostFn::HWait, WasiHostFn::ThreadDelay],
    ),
    ("args_sizes_get", &[I32, I32], &[WasiHostFn::ArgInto]),
    ("args_get", &[I32, I32], &[WasiHostFn::ArgInto]),
    ("environ_sizes_get", &[I32, I32], &[WasiHostFn::EnvInto]),
    ("environ_get", &[I32, I32], &[WasiHostFn::EnvInto]),
    ("fd_prestat_get", &[I32, I32], &[WasiHostFn::HOpen]),
    (
        "fd_prestat_dir_name",
        &[I32, I32, I32],
        &[WasiHostFn::HOpen],
    ),
    (
        "path_open",
        &[I32, I32, I32, I32, I32, I64, I64, I32, I32],
        &[WasiHostFn::HOpen],
    ),
    ("fd_close", &[I32], &[WasiHostFn::HOpen]),
    ("fd_filestat_get", &[I32, I32], &[WasiHostFn::HOpen]),
];

/// The static memory of the effects: an iovec and the number of bytes that WASI moved, then the
/// state of the standard handles, which only the effects of ADR 0196 use.
const TRANSFER_BYTES: usize = 16;
/// Whether each handle is closed, one byte each.
const CLOSED: i32 = 16;
/// The encoding of each handle, one byte each.
const ENCODING: i32 = 20;
/// The first byte that `rt_hwait` read and that is left, and the number of these bytes.
const AHEAD_AT: i32 = 24;
const AHEAD_LEN: i32 = 28;
/// Two subscriptions, two events and the number of events of `poll_oneoff`.
const SUBSCRIPTIONS: i32 = 32;
const EVENTS: i32 = 128;
const EVENT_COUNT: i32 = 192;
/// The number of strings, and of their bytes.
const SIZES: i32 = 200;
const AHEAD: i32 = 208;
const AHEAD_BYTES: i32 = 256;
const STATE_BYTES: usize = (AHEAD + AHEAD_BYTES) as usize;
/// Extra scratch for `rt_hopen` and the non-reused guest handle table (ADR 0382).
/// Each entry in `HANDLE_PTR` is 8 bytes: `fd: i32, closed: u8, encoding: u8, readable: u8, writable: u8`.
const PRESTAT: i32 = STATE_BYTES as i32; // 464..472
const PRESTAT_NAME: i32 = PRESTAT + 8; // 472..476
const OPENED_FD: i32 = PRESTAT_NAME + 4; // 476..480
const FILESTAT: i32 = OPENED_FD + 4; // 480..544
const HANDLE_COUNT: i32 = FILESTAT + 64; // 544..548
const HANDLE_CAP: i32 = HANDLE_COUNT + 4; // 548..552
const HANDLE_PTR: i32 = HANDLE_CAP + 4; // 552..556
const FILE_STATE_BYTES: usize = (HANDLE_PTR + 8) as usize; // 560, 8-byte aligned

/// The effects of one module that it provides itself.
#[derive(Default)]
pub(super) struct WasiHostFns {
    fns: Vec<(HostImportSpec, WasiHostFn)>,
}

impl WasiHostFns {
    /// Takes the `rt_` effects out of `imports`, which keeps its order.
    pub(super) fn take_from(imports: &mut Vec<HostImportSpec>) -> Result<Self, LowerError> {
        let mut fns = Vec::new();
        let mut kept = Vec::new();
        for spec in std::mem::take(imports) {
            if spec.module != DEFAULT_HOST_IMPORT_MODULE || !spec.name.starts_with("rt_") {
                kept.push(spec);
                continue;
            }
            match wasi_host_fn(&spec.name) {
                Some((f, params)) if params == spec.param_count && !spec.metered => {
                    fns.push((spec, f));
                }
                _ => {
                    return Err(LowerError::new(format!(
                        "host effect '{}' has no WASI implementation",
                        spec.name
                    )));
                }
            }
        }
        *imports = kept;
        Ok(Self { fns })
    }

    pub(super) fn len(&self) -> usize {
        self.fns.len()
    }

    /// The functions of WASI that the effects need besides `fd_write`.
    pub(super) fn wasi_imports(&self) -> Vec<(&'static str, &'static [u8])> {
        WASI_IMPORTS
            .iter()
            .filter(|(_, _, users)| self.fns.iter().any(|(_, f)| users.contains(f)))
            .map(|&(name, params, _)| (name, params))
            .collect()
    }

    fn has_hopen(&self) -> bool {
        self.fns.iter().any(|(_, f)| *f == WasiHostFn::HOpen)
    }

    /// Whether an effect keeps or reads the state of a handle.
    fn has_state(&self) -> bool {
        self.fns.iter().any(|(_, f)| {
            !matches!(
                f,
                WasiHostFn::PutStr
                    | WasiHostFn::HPutBytes
                    | WasiHostFn::HGetSomeInto
                    | WasiHostFn::Unsupported
            )
        })
    }

    /// The size of the zeroed memory that [`Self::bodies`] needs.
    pub(super) fn scratch_bytes(&self) -> usize {
        if self.has_hopen() {
            FILE_STATE_BYTES
        } else if self.has_state() {
            STATE_BYTES
        } else {
            TRANSFER_BYTES
        }
    }

    pub(super) fn specs(&self) -> impl Iterator<Item = &HostImportSpec> {
        self.fns.iter().map(|(spec, _)| spec)
    }

    /// The function bodies, in the order of [`Self::specs`]. `scratch` is the address of the
    /// memory, and `first_import` the index of the first function of [`Self::wasi_imports`].
    pub(super) fn bodies(&self, fd_write: u32, first_import: u32, scratch: i32) -> Vec<Vec<u8>> {
        let imports = self.wasi_imports();
        // Only the bodies of the effects that use an import read its index.
        let import = |name: &str| {
            let at = imports.iter().position(|(n, _)| *n == name).unwrap_or(0);
            first_import + at as u32
        };
        let state = self.has_state().then_some(scratch);
        let has_files = self.has_hopen();
        let fd_close = has_files.then(|| import("fd_close"));
        self.fns
            .iter()
            .map(|(_, f)| match f {
                WasiHostFn::PutStr => build_putstr(fd_write, scratch),
                WasiHostFn::HPutBytes => build_hput_bytes(fd_write, scratch, state, has_files),
                WasiHostFn::HGetSomeInto => {
                    build_hget_some_into(import("fd_read"), scratch, state, has_files)
                }
                WasiHostFn::MonotonicNow => build_clock_now(import("clock_time_get"), scratch, 1),
                WasiHostFn::RealtimeNow => build_clock_now(import("clock_time_get"), scratch, 0),
                WasiHostFn::HOpen => build_hopen(
                    import("fd_prestat_get"),
                    import("fd_prestat_dir_name"),
                    import("path_open"),
                    import("fd_close"),
                    import("fd_filestat_get"),
                    scratch,
                ),
                WasiHostFn::HClose => build_hclose(scratch, fd_close),
                WasiHostFn::HCheck => build_hcheck(scratch, has_files),
                WasiHostFn::HWait => {
                    build_hwait(import("poll_oneoff"), import("fd_read"), scratch, has_files)
                }
                WasiHostFn::HandleEncoding => build_handle_encoding(scratch, has_files),
                WasiHostFn::HandleSetEncoding => build_handle_set_encoding(scratch, has_files),
                WasiHostFn::ArgInto => {
                    build_arg_into(import("args_sizes_get"), import("args_get"), scratch)
                }
                WasiHostFn::EnvInto => {
                    build_env_into(import("environ_sizes_get"), import("environ_get"), scratch)
                }
                WasiHostFn::ThreadDelay => build_thread_delay(import("poll_oneoff"), scratch),
                WasiHostFn::Unsupported => {
                    let mut b = vec![0];
                    i64_const(&mut b, RC_UNSUPPORTED);
                    b.push(0x0B);
                    b
                }
            })
            .collect()
    }
}

fn build_clock_now(clock_time_get: u32, scratch: i32, clock_id: i32) -> Vec<u8> {
    let mut b = vec![0]; // No locals.
    i32_const(&mut b, clock_id);
    i64_const(&mut b, 1); // Nanosecond precision.
    i32_const(&mut b, scratch);
    b.push(0x10); // call
    write_u32_leb(&mut b, clock_time_get);
    b.extend([0x45, 0x04, 0x7e]); // i32.eqz; if (result i64)
    i32_const(&mut b, scratch);
    b.extend([0x29, 3, 0, 0x05]); // i64.load; else
    i64_const(&mut b, i64::MIN);
    b.extend([0x0b, 0x0b]); // end if; end function
    b
}

fn i32_const(b: &mut Vec<u8>, v: i32) {
    b.push(0x41);
    write_i32_leb(b, v);
}

fn i64_const(b: &mut Vec<u8>, v: i64) {
    b.push(0x42);
    write_i64_leb(b, v);
}

fn get(b: &mut Vec<u8>, local: u32) {
    b.push(0x20);
    write_u32_leb(b, local);
}

fn set(b: &mut Vec<u8>, local: u32) {
    b.push(0x21);
    write_u32_leb(b, local);
}

/// `i32.load` of the address on the stack plus `offset`.
fn load(b: &mut Vec<u8>, offset: u32) {
    b.extend([0x28, 2]);
    write_u32_leb(b, offset);
}

/// `return value` when the i32 on the stack is not zero.
fn return_if(b: &mut Vec<u8>, value: i64) {
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    i64_const(b, value);
    b.extend([0x0F, 0x0B]);
}

/// Locals that follow the parameters.
struct Locals {
    /// Address of the next byte to move.
    ptr: u32,
    /// Bytes left to move.
    rest: u32,
    /// Result of the last WASI call, then the number of bytes that it moved.
    rc: u32,
}

/// Starts a body with the three i32 locals after `params` parameters.
fn start(params: u32) -> (Vec<u8>, Locals) {
    let locals = Locals {
        ptr: params,
        rest: params + 1,
        rc: params + 2,
    };
    (vec![1, 3, VALTYPE_I32], locals)
}

/// Points `ptr` and `rest` to the bytes of the string or byte array in parameter `object`.
fn all_bytes(b: &mut Vec<u8>, object: u32, l: &Locals) {
    get(b, object);
    b.push(0xA7);
    set(b, l.ptr);
    get(b, l.ptr);
    load(b, 8);
    set(b, l.rest);
    get(b, l.ptr);
    i32_const(b, 16);
    b.push(0x6A);
    set(b, l.ptr);
}

/// Checks the parameters `(handle, object, len)`, and limits `rest` to `len`.
fn checked_bytes_with(b: &mut Vec<u8>, l: &Locals) {
    get(b, 1);
    b.push(0x50); // i64.eqz
    return_if(b, RC_NOT_FOUND);
    get(b, 2);
    i64_const(b, 0);
    b.push(0x57); // i64.le_s
    return_if(b, 0);
    all_bytes(b, 1, l);
    get(b, 2);
    get(b, l.rest);
    b.extend([0xAD, 0x53]); // i64.extend_i32_u, i64.lt_s
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(b, 2);
    b.push(0xA7);
    set(b, l.rest);
    b.push(0x0B);
}

fn checked_bytes(b: &mut Vec<u8>, l: &Locals, way: Way, state: Option<i32>) {
    checked_handle(b, state);
    checked_way(b, way);
    checked_bytes_with(b, l);
}

/// Calls `call(fd, iovec of ptr and rest, 1, count)` until it is not interrupted. Leaves the
/// number of bytes in `rc`; on a failure it returns, or stops with success when `ignore_errors`.
fn call_until_done(
    b: &mut Vec<u8>,
    call: u32,
    fd: impl Fn(&mut Vec<u8>),
    scratch: i32,
    l: &Locals,
    ignore_errors: bool,
) {
    for (at, local) in [(0, l.ptr), (4, l.rest)] {
        i32_const(b, scratch);
        get(b, local);
        b.extend([0x36, 2, at]);
    }
    b.extend([0x03, BLOCKTYPE_EMPTY]); // loop
    fd(b);
    i32_const(b, scratch);
    i32_const(b, 1);
    i32_const(b, scratch + 8);
    b.push(0x10);
    write_u32_leb(b, call);
    set(b, l.rc);
    get(b, l.rc);
    i32_const(b, ERRNO_INTR);
    b.push(0x46); // i32.eq
    b.extend([0x0D, 0]); // br_if
    b.push(0x0B);
    if ignore_errors {
        get(b, l.rc);
        return_if(b, 0);
    } else {
        for &(errno, rc) in ERRNOS {
            get(b, l.rc);
            i32_const(b, errno);
            b.push(0x46);
            return_if(b, rc);
        }
        get(b, l.rc);
        return_if(b, RC_UNSUPPORTED);
    }
    i32_const(b, scratch);
    load(b, 8);
    set(b, l.rc);
}

/// Writes `rest` bytes from `ptr` and returns 0.
fn write_all(
    b: &mut Vec<u8>,
    fd_write: u32,
    fd: impl Fn(&mut Vec<u8>),
    scratch: i32,
    l: &Locals,
    ignore_errors: bool,
) {
    b.extend([0x03, BLOCKTYPE_EMPTY]); // loop
    get(b, l.rest);
    b.push(0x45); // i32.eqz
    return_if(b, 0);
    call_until_done(b, fd_write, fd, scratch, l, ignore_errors);
    get(b, l.rc);
    b.push(0x45);
    return_if(b, if ignore_errors { 0 } else { RC_UNSUPPORTED });
    get(b, l.ptr);
    get(b, l.rc);
    b.push(0x6A);
    set(b, l.ptr);
    get(b, l.rest);
    get(b, l.rc);
    b.push(0x6B);
    set(b, l.rest);
    b.extend([0x0C, 0]); // br
    b.push(0x0B);
    b.extend([0x00, 0x0B]); // unreachable, end
}

fn build_putstr(fd_write: u32, scratch: i32) -> Vec<u8> {
    let (mut b, l) = start(1);
    get(&mut b, 0);
    b.push(0x50);
    return_if(&mut b, 0);
    all_bytes(&mut b, 0, &l);
    write_all(&mut b, fd_write, |b| i32_const(b, 1), scratch, &l, true);
    b
}

fn build_hput_bytes(fd_write: u32, scratch: i32, state: Option<i32>, has_files: bool) -> Vec<u8> {
    if !has_files {
        let (mut b, l) = start(3);
        checked_bytes(&mut b, &l, Way::Writes, state);
        write_all(&mut b, fd_write, fd_param, scratch, &l, false);
        return b;
    }
    let state = state.expect("has_files implies state");
    let locals = Locals {
        ptr: 3,
        rest: 4,
        rc: 5,
    };
    let fd_local = 6;
    let entry_local = 7;
    let mut b = vec![1, 5, VALTYPE_I32];
    resolve_open_handle(
        &mut b,
        state,
        Some(fd_local),
        entry_local,
        Some(Way::Writes),
    );
    checked_bytes_with(&mut b, &locals);
    write_all(
        &mut b,
        fd_write,
        |b| get(b, fd_local),
        scratch,
        &locals,
        false,
    );
    b
}

fn build_hget_some_into(
    fd_read: u32,
    scratch: i32,
    state: Option<i32>,
    has_files: bool,
) -> Vec<u8> {
    let (mut b, l, fd_local) = if has_files {
        let state = state.expect("has_files implies state");
        let l = Locals {
            ptr: 3,
            rest: 4,
            rc: 5,
        };
        let fd_local = 6;
        let entry_local = 7;
        let mut b = vec![1, 5, VALTYPE_I32];
        resolve_open_handle(&mut b, state, Some(fd_local), entry_local, Some(Way::Reads));
        checked_bytes_with(&mut b, &l);
        (b, l, Some(fd_local))
    } else {
        let (mut b, l) = start(3);
        checked_bytes(&mut b, &l, Way::Reads, state);
        (b, l, None)
    };
    get(&mut b, l.rest);
    b.push(0x45);
    return_if(&mut b, 0);
    if let Some(state) = state {
        // `AHEAD` belongs strictly to standard input (guest handle 0).
        if has_files {
            get(&mut b, 0);
            b.push(0x50); // i64.eqz
            load_state(&mut b, state + AHEAD_LEN);
            b.push(0x71); // i32.and
        } else {
            load_state(&mut b, state + AHEAD_LEN);
        }
        b.extend([0x04, BLOCKTYPE_EMPTY]);
        // rest = min(rest, ahead_len)
        load_state(&mut b, state + AHEAD_LEN);
        get(&mut b, l.rest);
        b.push(0x49); // i32.lt_u
        b.extend([0x04, BLOCKTYPE_EMPTY]);
        load_state(&mut b, state + AHEAD_LEN);
        set(&mut b, l.rest);
        b.push(0x0B);
        load_state(&mut b, state + AHEAD_AT);
        set(&mut b, l.rc);
        i32_const(&mut b, state + AHEAD_AT);
        get(&mut b, l.rc);
        get(&mut b, l.rest);
        b.extend([0x6A, 0x36, 2, 0]);
        i32_const(&mut b, state + AHEAD_LEN);
        load_state(&mut b, state + AHEAD_LEN);
        get(&mut b, l.rest);
        b.extend([0x6B, 0x36, 2, 0]);
        // `rest` counts down in the copy, so the result goes on the stack before it.
        get(&mut b, l.rest);
        b.push(0xAD);
        copy(&mut b, l.ptr, l.rc, l.rest);
        b.extend([0x0F, 0x0B]);
    }
    match fd_local {
        Some(fd) => call_until_done(&mut b, fd_read, |b| get(b, fd), scratch, &l, false),
        None => call_until_done(&mut b, fd_read, fd_param, scratch, &l, false),
    }
    get(&mut b, l.rc);
    b.extend([0xAD, 0x0B]);
    b
}

/// The file descriptor of parameter 0.
fn fd_param(b: &mut Vec<u8>) {
    get(b, 0);
    b.push(0xA7);
}

#[derive(Clone, Copy)]
enum Way {
    Reads,
    Writes,
}

/// Loads the i32 at a fixed address.
fn load_state(b: &mut Vec<u8>, at: i32) {
    i32_const(b, at);
    load(b, 0);
}

/// Loads the byte at the address on the stack.
fn load_byte(b: &mut Vec<u8>) {
    b.extend([0x2D, 0, 0]);
}

/// Pushes the address of the byte of handle 0 to 2 in parameter 0 in the array at `array`.
fn handle_byte(b: &mut Vec<u8>, array: i32) {
    fd_param(b);
    i32_const(b, array);
    b.push(0x6A);
}

/// Returns `RC_CLOSED` when parameter 0 is not an open handle. No other than the standard
/// handles exists.
fn checked_handle(b: &mut Vec<u8>, state: Option<i32>) {
    get(b, 0);
    i64_const(b, 2);
    b.push(0x56); // i64.gt_u
    return_if(b, RC_CLOSED);
    if let Some(state) = state {
        handle_byte(b, state + CLOSED);
        load_byte(b);
        return_if(b, RC_CLOSED);
    }
}

/// Returns `RC_WRONG_WAY` when the standard handle of parameter 0 has the other way.
fn checked_way(b: &mut Vec<u8>, way: Way) {
    get(b, 0);
    b.push(0x50); // i64.eqz
    if matches!(way, Way::Reads) {
        b.push(0x45);
    }
    return_if(b, RC_WRONG_WAY);
}

/// Copies `len` bytes from `from` to `to`, which can overlap when `to` is before `from`. The
/// locals change.
fn copy(b: &mut Vec<u8>, to: u32, from: u32, len: u32) {
    b.extend([0x02, BLOCKTYPE_EMPTY, 0x03, BLOCKTYPE_EMPTY]); // block, loop
    get(b, len);
    b.extend([0x45, 0x0D, 1]); // i32.eqz, br_if out
    get(b, to);
    get(b, from);
    load_byte(b);
    b.extend([0x3A, 0, 0]); // i32.store8
    for (local, op) in [(to, 0x6A), (from, 0x6A), (len, 0x6B)] {
        get(b, local);
        i32_const(b, 1);
        b.push(op);
        set(b, local);
    }
    b.extend([0x0C, 0, 0x0B, 0x0B]); // br, end, end
}

fn call(b: &mut Vec<u8>, idx: u32) {
    b.push(0x10);
    write_u32_leb(b, idx);
}

fn return_if_errno(b: &mut Vec<u8>, rc_local: u32) {
    get(b, rc_local);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    for &(errno, rc) in HOPEN_ERRNOS {
        get(b, rc_local);
        i32_const(b, errno);
        b.push(0x46);
        return_if(b, rc);
    }
    i64_const(b, RC_UNSUPPORTED);
    b.extend([0x0F, 0x0B]);
}

fn close_fd_ignore(b: &mut Vec<u8>, fd_local: u32, fd_close: u32) {
    get(b, fd_local);
    call(b, fd_close);
    b.push(0x1A); // drop
}

/// Checks that `param 0` refers to an open guest handle (0..=2 for stdio or `3..3+HANDLE_COUNT`
/// in the non-reused handle table). Sets `entry_local` to `0` for stdio or the table entry
/// pointer for a file handle, and optionally stores the WASI `fd` in `fd_local`.
fn resolve_open_handle(
    b: &mut Vec<u8>,
    state: i32,
    fd_local: Option<u32>,
    entry_local: u32,
    way: Option<Way>,
) {
    get(b, 0);
    i64_const(b, 2);
    b.push(0x56); // i64.gt_u
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    // File handle >= 3: guard in u64 before truncating to i32.
    get(b, 0);
    i64_const(b, 3);
    b.push(0x7D); // i64.sub
    load_state(b, state + HANDLE_COUNT);
    b.push(0xAD); // i64.extend_i32_u
    b.push(0x5A); // i64.ge_u
    return_if(b, RC_CLOSED);
    load_state(b, state + HANDLE_PTR);
    get(b, 0);
    b.push(0xA7);
    i32_const(b, 3);
    b.push(0x6B);
    i32_const(b, 3);
    b.push(0x74); // * 8
    b.push(0x6A);
    set(b, entry_local);
    get(b, entry_local);
    b.extend([0x2D, 0, 4]); // closed
    return_if(b, RC_CLOSED);
    if let Some(way) = way {
        let offset = match way {
            Way::Reads => 6,
            Way::Writes => 7,
        };
        get(b, entry_local);
        b.extend([0x2D, 0, offset]);
        b.push(0x45); // == 0
        return_if(b, RC_WRONG_WAY);
    }
    if let Some(fd) = fd_local {
        get(b, entry_local);
        load(b, 0);
        set(b, fd);
    }
    b.push(0x05); // else: standard handle 0..=2
    handle_byte(b, state + CLOSED);
    load_byte(b);
    return_if(b, RC_CLOSED);
    if let Some(way) = way {
        checked_way(b, way);
    }
    i32_const(b, 0);
    set(b, entry_local);
    if let Some(fd) = fd_local {
        fd_param(b);
        set(b, fd);
    }
    b.push(0x0B);
}

fn reject_dot_dot(b: &mut Vec<u8>, ptr: u32, seg_start: u32, seg_end: u32) {
    get(b, seg_end);
    get(b, seg_start);
    b.push(0x6B);
    i32_const(b, 2);
    b.push(0x46);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(b, ptr);
    get(b, seg_start);
    b.push(0x6A);
    load_byte(b);
    i32_const(b, i32::from(b'.'));
    b.push(0x46);
    get(b, ptr);
    get(b, seg_start);
    b.push(0x6A);
    b.extend([0x2D, 0, 1]);
    i32_const(b, i32::from(b'.'));
    b.push(0x46);
    b.push(0x71);
    return_if(b, RC_PERMISSION);
    b.push(0x0B);
}

/// Opens a read-only file relative to the unique WASI `.` preopen (ADR 0382).
fn build_hopen(
    fd_prestat_get: u32,
    fd_prestat_dir_name: u32,
    path_open: u32,
    fd_close: u32,
    fd_filestat_get: u32,
    state: i32,
) -> Vec<u8> {
    let l = Locals {
        ptr: 2,
        rest: 3,
        rc: 4,
    };
    let i = 5;
    let seg_start = 6;
    let fd = 7;
    let found = 8;
    let preopen_fd = 9;
    let count = 10;
    let cap = 11;
    let table = 12;
    let new_cap = 13;
    let new_ptr = 14;
    let new_end = 15;
    let mut out = vec![1, 14, VALTYPE_I32];
    let b = &mut out;

    // Only ReadMode (0) is supported.
    get(b, 1);
    b.push(0x50); // i64.eqz
    b.push(0x45); // i32.eqz (mode != 0)
    return_if(b, RC_UNSUPPORTED);

    // Reject null or empty path.
    get(b, 0);
    b.push(0x50);
    return_if(b, RC_NOT_FOUND);
    all_bytes(b, 0, &l);
    get(b, l.rest);
    b.push(0x45);
    return_if(b, RC_NOT_FOUND);

    // Reject absolute paths (leading '/').
    get(b, l.ptr);
    load_byte(b);
    i32_const(b, i32::from(b'/'));
    b.push(0x46);
    return_if(b, RC_PERMISSION);

    // Reject embedded NUL bytes and any `..` path component.
    i32_const(b, 0);
    set(b, i);
    i32_const(b, 0);
    set(b, seg_start);
    b.extend([0x02, BLOCKTYPE_EMPTY, 0x03, BLOCKTYPE_EMPTY]);
    get(b, i);
    get(b, l.rest);
    b.extend([0x4F, 0x0D, 1]); // i32.ge_u, br_if out
    get(b, l.ptr);
    get(b, i);
    b.push(0x6A);
    load_byte(b);
    set(b, l.rc);
    get(b, l.rc);
    b.push(0x45);
    return_if(b, RC_NOT_FOUND);
    get(b, l.rc);
    i32_const(b, i32::from(b'/'));
    b.push(0x46);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    reject_dot_dot(b, l.ptr, seg_start, i);
    get(b, i);
    i32_const(b, 1);
    b.push(0x6A);
    set(b, seg_start);
    b.push(0x0B);
    get(b, i);
    i32_const(b, 1);
    b.push(0x6A);
    set(b, i);
    b.extend([0x0C, 0, 0x0B, 0x0B]);
    reject_dot_dot(b, l.ptr, seg_start, l.rest);

    // Locate the unique preopened directory with guest name ".".
    i32_const(b, 3);
    set(b, fd);
    i32_const(b, 0);
    set(b, found);
    i32_const(b, 0);
    set(b, preopen_fd);
    b.extend([0x02, BLOCKTYPE_EMPTY, 0x03, BLOCKTYPE_EMPTY]);
    get(b, fd);
    i32_const(b, state + PRESTAT);
    call(b, fd_prestat_get);
    set(b, l.rc);
    get(b, l.rc);
    i32_const(b, ERRNO_BADF);
    b.extend([0x46, 0x0D, 1]);
    return_if_errno(b, l.rc);
    i32_const(b, state + PRESTAT);
    load_byte(b);
    b.push(0x45); // preopentype::dir == 0
    load_state(b, state + PRESTAT + 4);
    i32_const(b, 1);
    b.push(0x46); // pr_name_len == 1
    b.push(0x71);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(b, fd);
    i32_const(b, state + PRESTAT_NAME);
    i32_const(b, 1);
    call(b, fd_prestat_dir_name);
    set(b, l.rc);
    return_if_errno(b, l.rc);
    i32_const(b, state + PRESTAT_NAME);
    load_byte(b);
    i32_const(b, i32::from(b'.'));
    b.push(0x46);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(b, found);
    i32_const(b, 1);
    b.push(0x6A);
    set(b, found);
    get(b, found);
    i32_const(b, 1);
    b.push(0x4B); // found > 1
    return_if(b, RC_PERMISSION);
    get(b, fd);
    set(b, preopen_fd);
    b.push(0x0B);
    b.push(0x0B);
    get(b, fd);
    i32_const(b, 1);
    b.push(0x6A);
    set(b, fd);
    b.extend([0x0C, 0, 0x0B, 0x0B]);
    get(b, found);
    i32_const(b, 1);
    b.push(0x47); // found != 1
    return_if(b, RC_PERMISSION);

    // Open with read-only rights and without following a final symlink.
    b.extend([0x03, BLOCKTYPE_EMPTY]);
    get(b, preopen_fd);
    i32_const(b, 0); // dirflags = 0 (no symlink_follow)
    get(b, l.ptr);
    get(b, l.rest);
    i32_const(b, 0); // oflags = 0
    i64_const(b, RIGHT_FD_READ | RIGHT_FD_FILESTAT_GET);
    i64_const(b, 0); // fs_rights_inheriting = 0
    i32_const(b, 0); // fdflags = 0
    i32_const(b, state + OPENED_FD);
    call(b, path_open);
    set(b, l.rc);
    get(b, l.rc);
    i32_const(b, ERRNO_INTR);
    b.extend([0x46, 0x0D, 0, 0x0B]);
    return_if_errno(b, l.rc);
    load_state(b, state + OPENED_FD);
    set(b, fd);

    // Reject directories and symlinks.
    get(b, fd);
    i32_const(b, state + FILESTAT);
    call(b, fd_filestat_get);
    set(b, l.rc);
    get(b, l.rc);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    close_fd_ignore(b, fd, fd_close);
    return_if_errno(b, l.rc);
    b.push(0x0B);

    i32_const(b, state + FILESTAT + 16);
    load_byte(b);
    i32_const(b, FILETYPE_DIRECTORY);
    b.push(0x46);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    close_fd_ignore(b, fd, fd_close);
    i64_const(b, RC_WRONG_TYPE);
    b.extend([0x0F, 0x0B]);

    i32_const(b, state + FILESTAT + 16);
    load_byte(b);
    i32_const(b, FILETYPE_SYMLINK);
    b.push(0x46);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    close_fd_ignore(b, fd, fd_close);
    i64_const(b, RC_PERMISSION);
    b.extend([0x0F, 0x0B]);

    // Grow the non-reused guest handle table when full.
    load_state(b, state + HANDLE_COUNT);
    set(b, count);
    load_state(b, state + HANDLE_CAP);
    set(b, cap);
    load_state(b, state + HANDLE_PTR);
    set(b, table);

    get(b, count);
    get(b, cap);
    b.push(0x46);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(b, cap);
    i32_const(b, MAX_HANDLES);
    b.push(0x4F);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    close_fd_ignore(b, fd, fd_close);
    i64_const(b, RC_FULL);
    b.extend([0x0F, 0x0B]);
    i32_const(b, 16);
    get(b, cap);
    i32_const(b, 1);
    b.push(0x74);
    get(b, cap);
    b.push(0x45);
    b.push(0x1B); // select: cap == 0 ? 16 : cap * 2
    set(b, new_cap);
    b.push(0x23);
    write_u32_leb(b, crate::wasm_embed::GL_HEAP_PTR);
    i32_const(b, 7);
    b.push(0x6A);
    i32_const(b, -8);
    b.push(0x71);
    set(b, new_ptr);
    get(b, new_ptr);
    get(b, new_cap);
    i32_const(b, 3);
    b.push(0x74);
    b.push(0x6A);
    set(b, new_end);
    get(b, new_end);
    get(b, new_ptr);
    b.push(0x49); // overflow
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    close_fd_ignore(b, fd, fd_close);
    i64_const(b, RC_FULL);
    b.extend([0x0F, 0x0B]);
    get(b, new_end);
    i32_const(b, 1);
    b.push(0x6B);
    i32_const(b, 16);
    b.push(0x76);
    i32_const(b, 1);
    b.push(0x6A);
    set(b, l.rc); // needed_pages
    get(b, l.rc);
    b.extend([0x3F, 0x00]); // memory.size
    b.push(0x4B);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(b, l.rc);
    b.extend([0x3F, 0x00]);
    b.push(0x6B);
    set(b, l.rc);
    crate::wasm_embed::push_grow_memory(b, l.rc);
    close_fd_ignore(b, fd, fd_close);
    i64_const(b, RC_FULL);
    b.extend([0x0F, 0x0B]);
    b.push(0x0B);
    get(b, new_end);
    b.push(0x24);
    write_u32_leb(b, crate::wasm_embed::GL_HEAP_PTR);
    get(b, count);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(b, new_ptr);
    set(b, i);
    get(b, table);
    set(b, seg_start);
    get(b, count);
    i32_const(b, 3);
    b.push(0x74);
    set(b, new_end);
    copy(b, i, seg_start, new_end);
    b.push(0x0B);
    i32_const(b, state + HANDLE_PTR);
    get(b, new_ptr);
    b.extend([0x36, 2, 0]);
    i32_const(b, state + HANDLE_CAP);
    get(b, new_cap);
    b.extend([0x36, 2, 0]);
    get(b, new_ptr);
    set(b, table);
    b.push(0x0B);

    // Append entry and advance monotonic handle count.
    get(b, table);
    get(b, count);
    i32_const(b, 3);
    b.push(0x74);
    b.push(0x6A);
    set(b, new_ptr);
    get(b, new_ptr);
    get(b, fd);
    b.extend([0x36, 2, 0]);
    get(b, new_ptr);
    i32_const(b, 0);
    b.extend([0x3A, 0, 4]); // closed = 0
    get(b, new_ptr);
    i32_const(b, 0);
    b.extend([0x3A, 0, 5]); // encoding = 0 (UTF-8)
    get(b, new_ptr);
    i32_const(b, 1);
    b.extend([0x3A, 0, 6]); // readable = 1
    get(b, new_ptr);
    i32_const(b, 0);
    b.extend([0x3A, 0, 7]); // writable = 0
    i32_const(b, state + HANDLE_COUNT);
    get(b, count);
    i32_const(b, 1);
    b.push(0x6A);
    b.extend([0x36, 2, 0]);
    get(b, count);
    i32_const(b, 3);
    b.push(0x6A);
    b.extend([0xAD, 0x0B]);
    out
}

fn build_hclose(state: i32, fd_close: Option<u32>) -> Vec<u8> {
    let Some(fd_close) = fd_close else {
        let mut b = vec![0];
        checked_handle(&mut b, None);
        handle_byte(&mut b, state + CLOSED);
        i32_const(&mut b, 1);
        b.extend([0x3A, 0, 0]);
        i64_const(&mut b, 0);
        b.push(0x0B);
        return b;
    };
    let entry_local = 1;
    let fd_local = 2;
    let rc_local = 3;
    let mut b = vec![1, 3, VALTYPE_I32];
    get(&mut b, 0);
    i64_const(&mut b, 2);
    b.push(0x56); // i64.gt_u
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(&mut b, 0);
    i64_const(&mut b, 3);
    b.push(0x7D);
    load_state(&mut b, state + HANDLE_COUNT);
    b.push(0xAD);
    b.push(0x5A); // i64.ge_u
    return_if(&mut b, RC_CLOSED);
    load_state(&mut b, state + HANDLE_PTR);
    get(&mut b, 0);
    b.push(0xA7);
    i32_const(&mut b, 3);
    b.push(0x6B);
    i32_const(&mut b, 3);
    b.push(0x74);
    b.push(0x6A);
    set(&mut b, entry_local);
    // Closing an already-closed handle succeeds without touching any fd.
    get(&mut b, entry_local);
    b.extend([0x2D, 0, 4]);
    return_if(&mut b, 0);
    get(&mut b, entry_local);
    i32_const(&mut b, 1);
    b.extend([0x3A, 0, 4]);
    get(&mut b, entry_local);
    load(&mut b, 0);
    set(&mut b, fd_local);
    get(&mut b, fd_local);
    call(&mut b, fd_close);
    set(&mut b, rc_local);
    get(&mut b, rc_local);
    i32_const(&mut b, ERRNO_INTR);
    b.push(0x46);
    get(&mut b, rc_local);
    i32_const(&mut b, ERRNO_BADF);
    b.push(0x46);
    b.push(0x72); // i32.or
    return_if(&mut b, 0);
    return_if_errno(&mut b, rc_local);
    i64_const(&mut b, 0);
    b.extend([0x0F, 0x0B]);
    // Standard handle 0..=2.
    handle_byte(&mut b, state + CLOSED);
    i32_const(&mut b, 1);
    b.extend([0x3A, 0, 0]);
    i64_const(&mut b, 0);
    b.push(0x0B);
    b
}

/// Parameter 1 is 0 for a handle that reads, 1 for one that writes, and 2 for either.
fn build_hcheck(state: i32, has_files: bool) -> Vec<u8> {
    if !has_files {
        let mut b = vec![0];
        checked_handle(&mut b, Some(state));
        for (number, way) in [(0, Way::Reads), (1, Way::Writes)] {
            get(&mut b, 1);
            i64_const(&mut b, number);
            b.push(0x51); // i64.eq
            b.extend([0x04, BLOCKTYPE_EMPTY]);
            checked_way(&mut b, way);
            b.push(0x0B);
        }
        i64_const(&mut b, 0);
        b.push(0x0B);
        return b;
    }
    let entry_local = 2;
    let mut b = vec![1, 1, VALTYPE_I32];
    resolve_open_handle(&mut b, state, None, entry_local, None);
    for (number, way, offset) in [(0, Way::Reads, 6), (1, Way::Writes, 7)] {
        get(&mut b, 1);
        i64_const(&mut b, number);
        b.push(0x51);
        b.extend([0x04, BLOCKTYPE_EMPTY]);
        get(&mut b, entry_local);
        b.extend([0x04, BLOCKTYPE_EMPTY]);
        get(&mut b, entry_local);
        b.extend([0x2D, 0, offset]);
        b.push(0x45);
        return_if(&mut b, RC_WRONG_WAY);
        b.push(0x05);
        checked_way(&mut b, way);
        b.push(0x0B);
        b.push(0x0B);
    }
    i64_const(&mut b, 0);
    b.push(0x0B);
    b
}

fn build_handle_encoding(state: i32, has_files: bool) -> Vec<u8> {
    if !has_files {
        let mut b = vec![0];
        checked_handle(&mut b, Some(state));
        handle_byte(&mut b, state + ENCODING);
        load_byte(&mut b);
        b.extend([0xAD, 0x0B]);
        return b;
    }
    let entry_local = 1;
    let mut b = vec![1, 1, VALTYPE_I32];
    resolve_open_handle(&mut b, state, None, entry_local, None);
    get(&mut b, entry_local);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(&mut b, entry_local);
    b.extend([0x2D, 0, 5]);
    b.extend([0xAD, 0x0F, 0x0B]);
    handle_byte(&mut b, state + ENCODING);
    load_byte(&mut b);
    b.extend([0xAD, 0x0B]);
    b
}

fn build_handle_set_encoding(state: i32, has_files: bool) -> Vec<u8> {
    if !has_files {
        let mut b = vec![0];
        checked_handle(&mut b, Some(state));
        handle_byte(&mut b, state + ENCODING);
        get(&mut b, 1);
        b.extend([0xA7, 0x3A, 0, 0]);
        i64_const(&mut b, 0);
        b.push(0x0B);
        return b;
    }
    let entry_local = 2;
    let mut b = vec![1, 1, VALTYPE_I32];
    resolve_open_handle(&mut b, state, None, entry_local, None);
    get(&mut b, entry_local);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(&mut b, entry_local);
    get(&mut b, 1);
    b.extend([0xA7, 0x3A, 0, 5]);
    i64_const(&mut b, 0);
    b.extend([0x0F, 0x0B]);
    handle_byte(&mut b, state + ENCODING);
    get(&mut b, 1);
    b.extend([0xA7, 0x3A, 0, 0]);
    i64_const(&mut b, 0);
    b.push(0x0B);
    b
}

/// Waits for parameter 1 milliseconds, or without a limit when it is negative, until the
/// standard input has bytes. Then it reads once, to tell the end of the input from bytes.
fn build_hwait(poll_oneoff: u32, fd_read: u32, state: i32, has_files: bool) -> Vec<u8> {
    let (mut out, l) = if has_files {
        let l = Locals {
            ptr: 2,
            rest: 3,
            rc: 4,
        };
        let entry_local = 5;
        let mut out = vec![1, 4, VALTYPE_I32];
        resolve_open_handle(&mut out, state, None, entry_local, Some(Way::Reads));
        get(&mut out, entry_local);
        return_if(&mut out, RC_UNSUPPORTED);
        (out, l)
    } else {
        let (mut out, l) = start(2);
        checked_handle(&mut out, Some(state));
        checked_way(&mut out, Way::Reads);
        (out, l)
    };
    let b = &mut out;
    load_state(b, state + AHEAD_LEN);
    return_if(b, 1);
    // The first subscription reads handle 0, so only its tag `fd_read` is not zero.
    i32_const(b, state + SUBSCRIPTIONS);
    i32_const(b, 1);
    b.extend([0x3A, 0, 8]);
    // The second is a relative time of the monotonic clock, in nanoseconds.
    i32_const(b, state + SUBSCRIPTIONS + 48);
    i32_const(b, 1);
    b.extend([0x36, 2, 16]);
    i32_const(b, state + SUBSCRIPTIONS + 48);
    // wasmtime reads the input beside the program, so a time of zero ends before it has looked.
    get(b, 1);
    i64_const(b, 10);
    get(b, 1);
    i64_const(b, 0);
    b.extend([0x52, 0x1B]); // i64.ne, select
    i64_const(b, 1_000_000);
    b.extend([0x7E, 0x37, 3, 24]); // i64.mul, i64.store
    b.extend([0x03, BLOCKTYPE_EMPTY]); // loop
    i32_const(b, state + SUBSCRIPTIONS);
    i32_const(b, state + EVENTS);
    // One subscription without a limit, else two.
    i32_const(b, 1);
    i32_const(b, 2);
    get(b, 1);
    i64_const(b, 0);
    b.extend([0x53, 0x1B]); // i64.lt_s, select
    i32_const(b, state + EVENT_COUNT);
    b.push(0x10);
    write_u32_leb(b, poll_oneoff);
    set(b, l.rc);
    get(b, l.rc);
    i32_const(b, ERRNO_INTR);
    b.extend([0x46, 0x0D, 0, 0x0B]); // i32.eq, br_if, end
    get(b, l.rc);
    return_if(b, RC_UNSUPPORTED);
    // No event of the input: the time is over.
    i32_const(b, 0);
    for event in 0..2 {
        load_state(b, state + EVENT_COUNT);
        i32_const(b, event);
        b.push(0x4B); // i32.gt_u
        i32_const(b, state + EVENTS + event * 32 + 10);
        load_byte(b);
        i32_const(b, 1);
        b.extend([0x46, 0x71, 0x72]); // i32.eq, i32.and, i32.or
    }
    b.push(0x45);
    return_if(b, 0);
    i32_const(b, state + AHEAD);
    set(b, l.ptr);
    i32_const(b, AHEAD_BYTES);
    set(b, l.rest);
    call_until_done(b, fd_read, fd_param, state, &l, false);
    get(b, l.rc);
    b.push(0x45);
    return_if(b, RC_EOF);
    for (at, local) in [(AHEAD_AT, l.ptr), (AHEAD_LEN, l.rc)] {
        i32_const(b, state + at);
        get(b, local);
        b.extend([0x36, 2, 0]);
    }
    i64_const(b, 1);
    b.push(0x0B);
    out
}

/// Sleeps for parameter 0 microseconds. A time of zero or less ends at once (ADR 0216).
fn build_thread_delay(poll_oneoff: u32, state: i32) -> Vec<u8> {
    /// Its nanoseconds fit into 64 bits.
    const LONGEST: i64 = 9_000_000_000_000_000;
    let mut out = vec![0];
    let b = &mut out;
    get(b, 0);
    i64_const(b, 0);
    b.push(0x57); // i64.le_s
    return_if(b, 0);
    // The subscription for the relative time of the monotonic clock that `rt_hwait` uses second.
    let subscription = state + SUBSCRIPTIONS + 48;
    i32_const(b, subscription);
    i32_const(b, 1);
    b.extend([0x36, 2, 16]);
    i32_const(b, subscription);
    get(b, 0);
    i64_const(b, LONGEST);
    get(b, 0);
    i64_const(b, LONGEST);
    b.extend([0x53, 0x1B]); // i64.lt_s, select
    i64_const(b, 1000);
    b.extend([0x7E, 0x37, 3, 24]); // i64.mul, i64.store
    b.extend([0x03, BLOCKTYPE_EMPTY]); // loop
    i32_const(b, subscription);
    i32_const(b, state + EVENTS);
    i32_const(b, 1);
    i32_const(b, state + EVENT_COUNT);
    b.push(0x10);
    write_u32_leb(b, poll_oneoff);
    i32_const(b, ERRNO_INTR);
    b.extend([0x46, 0x0D, 0, 0x0B]); // i32.eq, br_if, end
    i64_const(b, 0);
    b.push(0x0B);
    out
}

/// Locals of the functions that give a string of the system.
struct Strings {
    /// Address of the pointers to the strings: the bytes of the buffer.
    at: u32,
    /// Number of the strings that are left.
    left: u32,
    from: u32,
    to: u32,
    len: u32,
    /// Address and length of the name of a variable.
    name: u32,
    name_len: u32,
}

/// Starts a function with the buffer in parameter 1 and its size in parameter 2, and reads all
/// strings into the buffer. WASI gives all at once, so a buffer that is too small for them gives
/// the size that they need, before anything is written.
fn start_strings(sizes_get: u32, strings_get: u32, state: i32) -> (Vec<u8>, Strings) {
    let l = Strings {
        at: 3,
        left: 4,
        from: 5,
        to: 6,
        len: 7,
        name: 8,
        name_len: 9,
    };
    let mut out = vec![1, 7, VALTYPE_I32];
    let b = &mut out;
    i32_const(b, state + SIZES);
    i32_const(b, state + SIZES + 4);
    b.push(0x10);
    write_u32_leb(b, sizes_get);
    return_if(b, RC_UNSUPPORTED);
    load_state(b, state + SIZES);
    set(b, l.left);
    load_state(b, state + SIZES + 4);
    get(b, l.left);
    i32_const(b, 4);
    b.extend([0x6C, 0x6A]); // i32.mul, i32.add
    set(b, l.len);
    get(b, l.len);
    b.push(0xAD);
    get(b, 2);
    b.push(0x55); // i64.gt_s
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(b, l.len);
    b.extend([0xAD, 0x0F, 0x0B]);
    get(b, 1);
    b.push(0xA7);
    i32_const(b, 16);
    b.push(0x6A);
    set(b, l.at);
    get(b, l.at);
    get(b, l.at);
    get(b, l.left);
    i32_const(b, 4);
    b.extend([0x6C, 0x6A, 0x10]);
    write_u32_leb(b, strings_get);
    return_if(b, RC_UNSUPPORTED);
    (out, l)
}

/// Moves the string at `from` to the start of the buffer and returns its length.
fn return_string(b: &mut Vec<u8>, l: &Strings) {
    // len = strlen(from)
    i32_const(b, 0);
    set(b, l.len);
    b.extend([0x02, BLOCKTYPE_EMPTY, 0x03, BLOCKTYPE_EMPTY]);
    get(b, l.from);
    get(b, l.len);
    b.push(0x6A);
    load_byte(b);
    b.extend([0x45, 0x0D, 1]);
    get(b, l.len);
    i32_const(b, 1);
    b.push(0x6A);
    set(b, l.len);
    b.extend([0x0C, 0, 0x0B, 0x0B]);
    get(b, 1);
    b.push(0xA7);
    i32_const(b, 16);
    b.push(0x6A);
    set(b, l.to);
    get(b, l.len);
    b.push(0xAD);
    copy(b, l.to, l.from, l.len);
    b.push(0x0F);
}

fn build_arg_into(sizes_get: u32, args_get: u32, state: i32) -> Vec<u8> {
    let (mut b, l) = start_strings(sizes_get, args_get, state);
    get(&mut b, 0);
    get(&mut b, l.left);
    b.extend([0xAD, 0x5A]); // i64.ge_u
    return_if(&mut b, RC_NOT_FOUND);
    get(&mut b, l.at);
    get(&mut b, 0);
    b.push(0xA7);
    i32_const(&mut b, 4);
    b.extend([0x6C, 0x6A]);
    load(&mut b, 0);
    set(&mut b, l.from);
    return_string(&mut b, &l);
    b.push(0x0B);
    b
}

fn build_env_into(sizes_get: u32, environ_get: u32, state: i32) -> Vec<u8> {
    let (mut out, l) = start_strings(sizes_get, environ_get, state);
    let b = &mut out;
    b.extend([0x03, BLOCKTYPE_EMPTY]); // loop over the variables
    get(b, l.left);
    b.push(0x45);
    return_if(b, RC_NOT_FOUND);
    get(b, l.at);
    load(b, 0);
    set(b, l.from);
    get(b, l.at);
    i32_const(b, 4);
    b.push(0x6A);
    set(b, l.at);
    get(b, l.left);
    i32_const(b, 1);
    b.push(0x6B);
    set(b, l.left);
    get(b, 0);
    b.push(0xA7);
    set(b, l.name);
    get(b, l.name);
    load(b, 8);
    set(b, l.name_len);
    b.extend([0x03, BLOCKTYPE_EMPTY]); // loop over the bytes of the name
    get(b, l.name_len);
    b.extend([0x04, BLOCKTYPE_EMPTY]);
    get(b, l.from);
    load_byte(b);
    get(b, l.name);
    b.extend([0x2D, 0, 16]);
    b.extend([0x47, 0x0D, 2]); // i32.ne, br_if to the next variable
    for (local, op) in [(l.from, 0x6A), (l.name, 0x6A), (l.name_len, 0x6B)] {
        get(b, local);
        i32_const(b, 1);
        b.push(op);
        set(b, local);
    }
    b.extend([0x0C, 1, 0x0B, 0x0B]); // br, end if, end loop
    get(b, l.from);
    load_byte(b);
    i32_const(b, i32::from(b'='));
    b.extend([0x47, 0x0D, 0]); // i32.ne, br_if to the next variable
    get(b, l.from);
    i32_const(b, 1);
    b.push(0x6A);
    set(b, l.from);
    return_string(b, &l);
    b.extend([0x0B, 0x00, 0x0B]); // end loop, unreachable, end
    out
}
