//! Objects that `cc` can link on the AArch64 machine that runs the tests.

use mimoid::TargetTriple;
use mimoid::native::{NativeObject, NativeOsKind, elf, macho};

const MACOS: bool = cfg!(target_os = "macos");

pub const OS: NativeOsKind = if MACOS {
    NativeOsKind::Darwin
} else {
    NativeOsKind::LinuxGnu
};

#[allow(dead_code)]
pub const TARGET: TargetTriple = if MACOS {
    TargetTriple::Aarch64AppleDarwin
} else {
    TargetTriple::Aarch64UnknownLinuxGnu
};

/// The object file of code that was emitted for [`OS`].
pub fn emit_obj(obj: &NativeObject) -> Vec<u8> {
    if MACOS {
        macho::emit_macho_obj(obj)
    } else {
        elf::emit_elf_obj(obj, elf::ElfMachine::Aarch64, OS)
    }
}
