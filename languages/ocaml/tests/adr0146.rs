use mimoid::{
    CompileOptions, EmitKind, HostDispatchMode, TargetTriple, compile_frontend_core,
    link_frontend_modules,
};
use mimoid_lang_common::cli::compile_program;
use mimoid_ocaml::lower::FRONTEND;
use std::path::Path;
use std::process::Command;

/// The first cell of each step is reused for the second one. Its `float` is stored as it is and
/// is not dropped, and its list, which nothing else holds, is released.
#[test]
fn adr0146_i4_reuse_releases_only_the_fields_that_hold_memory() {
    let target = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        TargetTriple::X86_64UnknownLinuxGnu
    } else {
        return;
    };
    let src = r#"type t = T of int * float * int list
let () =
  let s = ref 0 in
  let f x ys = T (x land 1, float_of_int x, ys) in
  for i = 1 to 1000 do
    let xs = [i; i] in
    let ys = [i] in
    match f (1 lsl 61) xs with
    | T (a, _, _) -> (match f 2 ys with
      | T (_, d, _) -> s := !s + a + int_of_float d)
  done;
  if !s <> 2000 then failwith "wrong sum"
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("main.ml"), src)]).expect("compile");
    let linked = link_frontend_modules(&mods).expect("link");
    let lib = compile_frontend_core(
        &linked,
        &CompileOptions {
            target,
            emit: EmitKind::StaticLib,
            host_dispatch: HostDispatchMode::ContextTable,
            ..CompileOptions::default()
        },
    )
    .expect("compile native lib");
    let c_src = r#"#include <stdint.h>
#include <stdio.h>
extern int64_t __mimoid_heap_in_use(void);
extern int64_t mimoid_entry(void);
int main(void) {
    int64_t in_use[2];
    for (int i = 0; i < 2; i++) {
        if (mimoid_entry() != 0) return 1;
        in_use[i] = __mimoid_heap_in_use();
    }
    /* The first call leaves the values at the top level that it evaluated (ADR 0220). */
    printf("%lld\n", (long long)(in_use[1] - in_use[0]));
    return 0;
}
"#;
    let dir = std::env::temp_dir().join(format!("mimoid_ocaml_adr0146_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let (lib_path, c_path, exe) = (dir.join("lib.a"), dir.join("main.c"), dir.join("main"));
    std::fs::write(&lib_path, &lib.artifact).expect("write lib");
    std::fs::write(&c_path, c_src).expect("write c");
    let cc = Command::new("cc")
        .args([&c_path, &lib_path])
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("cc");
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let run = Command::new(&exe).output().expect("run");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(run.status.success(), "{run:?}");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "0\n");
}
