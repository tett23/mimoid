//! `rt_` host effects written with the functions of WASI Preview 1 (ADR 0196).

use super::*;
use mimoid_ir::options::DEFAULT_HOST_IMPORT_MODULE;

/// Result of an effect that this environment does not have, and of any other failure.
const RC_UNSUPPORTED: i64 = -3;
const RC_NOT_FOUND: i64 = -1;
const RC_PERMISSION: i64 = -2;

const ERRNO_ACCES: i32 = 2;
const ERRNO_BADF: i32 = 8;
const ERRNO_INTR: i32 = 27;
const ERRNO_PERM: i32 = 63;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WasiHostFn {
    PutStr,
    HPutBytes,
    HGetSomeInto,
    /// Files are not supported: the function returns `RC_UNSUPPORTED`.
    Unsupported,
}

/// The effect named `name`, with its number of arguments.
fn wasi_host_fn(name: &str) -> Option<(WasiHostFn, usize)> {
    Some(match name {
        "rt_putstr" => (WasiHostFn::PutStr, 1),
        "rt_hput_bytes" => (WasiHostFn::HPutBytes, 3),
        "rt_hget_some_into" => (WasiHostFn::HGetSomeInto, 3),
        "rt_does_file_exist" | "rt_path_is_symlink" | "rt_file_size" => {
            (WasiHostFn::Unsupported, 1)
        }
        "rt_read_file_into" => (WasiHostFn::Unsupported, 3),
        _ => return None,
    })
}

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

    pub(super) fn reads(&self) -> bool {
        self.fns.iter().any(|(_, f)| *f == WasiHostFn::HGetSomeInto)
    }

    pub(super) fn specs(&self) -> impl Iterator<Item = &HostImportSpec> {
        self.fns.iter().map(|(spec, _)| spec)
    }

    /// The function bodies, in the order of [`Self::specs`]. `scratch` is the address of 16
    /// zero bytes: an iovec and the number of bytes that WASI moved.
    pub(super) fn bodies(&self, fd_write: u32, fd_read: u32, scratch: i32) -> Vec<Vec<u8>> {
        self.fns
            .iter()
            .map(|(_, f)| match f {
                WasiHostFn::PutStr => build_putstr(fd_write, scratch),
                WasiHostFn::HPutBytes => build_hput_bytes(fd_write, scratch),
                WasiHostFn::HGetSomeInto => build_hget_some_into(fd_read, scratch),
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

/// Checks the parameters `(fd, object, len)`, and limits `rest` to `len`.
fn checked_bytes(b: &mut Vec<u8>, l: &Locals) {
    get(b, 0);
    i64_const(b, 0);
    b.push(0x53); // i64.lt_s
    get(b, 1);
    b.push(0x50); // i64.eqz
    b.push(0x72); // i32.or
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
        get(b, l.rc);
        i32_const(b, ERRNO_BADF);
        b.push(0x46);
        return_if(b, RC_NOT_FOUND);
        get(b, l.rc);
        i32_const(b, ERRNO_ACCES);
        b.push(0x46);
        get(b, l.rc);
        i32_const(b, ERRNO_PERM);
        b.push(0x46);
        b.push(0x72);
        return_if(b, RC_PERMISSION);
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

fn build_hput_bytes(fd_write: u32, scratch: i32) -> Vec<u8> {
    let (mut b, l) = start(3);
    checked_bytes(&mut b, &l);
    write_all(&mut b, fd_write, fd_param, scratch, &l, false);
    b
}

fn build_hget_some_into(fd_read: u32, scratch: i32) -> Vec<u8> {
    let (mut b, l) = start(3);
    checked_bytes(&mut b, &l);
    get(&mut b, l.rest);
    b.push(0x45);
    return_if(&mut b, 0);
    call_until_done(&mut b, fd_read, fd_param, scratch, &l, false);
    get(&mut b, l.rc);
    b.extend([0xAD, 0x0B]);
    b
}

/// The file descriptor of parameter 0.
fn fd_param(b: &mut Vec<u8>) {
    get(b, 0);
    b.push(0xA7);
}
