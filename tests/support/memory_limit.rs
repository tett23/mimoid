//! Starts a program that may use only a given amount of memory (ADR 0258).
//!
//! The limit does not pass to the children of the limited program, so give it to the program that
//! uses the memory (the executable, or `node`), not to a script that starts it.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::process::Command;
use std::sync::OnceLock;

/// What an executable reserves without using it: the 1 GiB run stack and the first arenas.
const NATIVE_RESERVED_MIB: u64 = 2 << 10;
/// What Node.js reserves without using it: its heaps, and 10 GiB for each wasm memory.
const NODE_RESERVED_MIB: u64 = 64 << 10;

/// `program` with at most `mib` MiB of memory.
pub fn command(program: impl AsRef<OsStr>, mib: u64) -> Command {
    limited(program.as_ref(), mib, NATIVE_RESERVED_MIB)
}

/// `node` with at most `mib` MiB of memory.
pub fn node(mib: u64) -> Command {
    limited(OsStr::new("node"), mib, NODE_RESERVED_MIB)
}

/// macOS limits the memory in use, and Linux the address space, which includes `reserved_mib`.
fn limited(program: &OsStr, mib: u64, reserved_mib: u64) -> Command {
    if cfg!(target_os = "linux") {
        let kib = (mib + reserved_mib) * 1024;
        let mut cmd = Command::new("sh");
        cmd.arg("-c")
            .arg(format!("ulimit -v {kib} && exec \"$0\" \"$@\""))
            .arg(program);
        cmd
    } else if has_taskpolicy_limit() {
        let mut cmd = Command::new("taskpolicy");
        cmd.arg("-m").arg(mib.to_string()).arg(program);
        cmd
    } else {
        Command::new(program)
    }
}

/// `taskpolicy` has no `-m` on macOS 15.
fn has_taskpolicy_limit() -> bool {
    static HAS_LIMIT: OnceLock<bool> = OnceLock::new();
    *HAS_LIMIT.get_or_init(|| {
        cfg!(target_os = "macos")
            && Command::new("taskpolicy")
                .args(["-m", "1024", "/usr/bin/true"])
                .output()
                .is_ok_and(|out| out.status.success())
    })
}
