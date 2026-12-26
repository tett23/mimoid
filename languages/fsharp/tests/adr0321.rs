//! ADR 0321: the strings of F# have UTF-16 units. The `.txt` files are what .NET SDK 8.0.428
//! prints for the programs of the same name.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, TargetTriple, compile_frontend_core, link_frontend_modules,
};
use mimoid_fsharp::exports::export_functions;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, outputs_wasm_and_native,
};
use std::path::Path;
use std::process::Command;

macro_rules! assert_prints_like_dotnet {
    ($name:literal) => {
        assert_e2e_without_and_with_optimization(
            &compile(include_str!(concat!("adr0321_", $name, ".fs"))).expect($name),
            include_str!(concat!("adr0321_", $name, ".txt")),
        )
    };
}

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)])
}

#[test]
fn adr0321_i1_fsharp_counts_utf16_units() {
    assert_prints_like_dotnet!("units");
}

#[test]
fn adr0321_i2_fsharp_keeps_lone_surrogates() {
    assert_prints_like_dotnet!("halves");
}

#[test]
fn adr0321_i4_fsharp_orders_utf16_units() {
    assert_prints_like_dotnet!("order");
}

/// The last unit of the program, the first half of a pair, is not written.
#[test]
fn adr0321_i5_fsharp_joins_surrogates_between_writes() {
    assert_prints_like_dotnet!("joined");
}

#[test]
fn adr0321_i3_fsharp_converts_at_the_boundaries() {
    let source = "module Main\n[<EntryPoint>]\nlet main _ =\n    printf \"日本\"\n    \
                  failwith \"é日本😀\"\n    0\n";
    for output in outputs_wasm_and_native(&compile(source).expect("compile")) {
        assert!(!output.status.success());
        assert_eq!(String::from_utf8_lossy(&output.stdout), "日本");
        let written = String::from_utf8_lossy(&output.stderr);
        let message = "Unhandled exception. System.Exception: é日本😀";
        assert!(written.contains(message), "{written}");
    }
}

const LIBRARY: &str = r#"module Lib
let mark = "é"
let twice (s: string) : string = mark + s + s
let size (s: string) = s.Length
let add (a: int) (b: int) = a + b
let same x = x
let names (xs: string list) = List.length xs
"#;

/// The library with the public functions `exports`.
fn library(exports: &[&str]) -> Result<Vec<FrontendCoreModule>, String> {
    let sources = [SourceText::utf8("Lib.fs", LIBRARY)];
    let mut mods = compile_program(&FRONTEND, &sources)?;
    let exports: Vec<_> = exports.iter().map(|&e| e.to_owned()).collect();
    export_functions(&sources, &mut mods, &exports)?;
    Ok(mods)
}

#[test]
fn adr0321_i3_fsharp_exports_take_and_give_utf8() {
    for (name, ty) in [("Lib__same", "'"), ("Lib__names", "string")] {
        let error = library(&[name]).expect_err(name);
        let start = format!("--export {name}: cannot change the strings of a function of the type");
        assert!(error.starts_with(&start) && error.contains(ty), "{error}");
    }
    assert!(library(&["Lib__none"]).is_err());
    let mods = library(&["Lib__twice", "Lib__size", "Lib__add"]).expect("compile");
    let public = mods.iter().flat_map(|m| &m.funcs).filter(|f| f.is_pub);
    let mut public: Vec<_> = public.map(|f| f.name.as_str()).collect();
    public.sort_unstable();
    public.retain(|&f| f != "mimoid_entry");
    assert_eq!(public, ["Lib__add", "Lib__size", "Lib__twice"]);

    let target = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        TargetTriple::X86_64UnknownLinuxGnu
    } else {
        return;
    };
    let options = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let linked = link_frontend_modules(&mods).expect("link");
    let lib = compile_frontend_core(&linked, &options).expect("compile native lib");
    let dir = std::env::temp_dir().join(format!("mimoid_fsharp_adr0321_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let (lib_path, c_path, exe) = (dir.join("lib.a"), dir.join("main.c"), dir.join("main"));
    std::fs::write(&lib_path, &lib.artifact).expect("write lib");
    std::fs::write(&c_path, CALLER).expect("write c");
    let cc = Command::new("cc")
        .args([&c_path, &lib_path])
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("cc");
    assert!(cc.status.success(), "{cc:?}");
    let run = Command::new(&exe).output().expect("run");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(String::from_utf8_lossy(&run.stdout), "16 é日😀日😀\n3 5\n");
}

/// A string has the count of references, the tag, the number of bytes, and the bytes in UTF-8.
const CALLER: &str = r#"#include <stdint.h>
#include <stdio.h>
struct text { int32_t rc; uint32_t tag, len, zero; char bytes[16]; };
extern struct text *Lib__twice(struct text *);
extern int64_t Lib__size(struct text *);
extern int64_t Lib__add(int64_t, int64_t);
static struct text given = { INT32_MAX, 0x53545200, 7, 0, "日😀" };
/* An integer of a function without types is tagged. */
#define VAL(n) (((int64_t)(n) << 1) | 1)
int main(void) {
    struct text *t = Lib__twice(&given);
    printf("%u %.*s\n", t->len, (int)t->len, t->bytes);
    printf("%lld %lld\n", (long long)Lib__size(&given) >> 1,
           (long long)Lib__add(VAL(2), VAL(3)) >> 1);
    return 0;
}
"#;
