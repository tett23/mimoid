//! Root ADR 0196: the wasm32-wasip1 executable runs `main`, and the other languages keep how a
//! closed pipe ends their executables.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_wasip1_start;
use std::path::Path;

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.fs"), src)]).expect("compile")
}

#[test]
fn adr0196_i10_wasip1_runs_main_once() {
    let src = "module Main\n\n[<EntryPoint>]\nlet main _ =\n  printfn \"a\"\n  0\n";
    assert_wasip1_start(&compile(src), "a\n");
}

#[cfg(unix)]
#[test]
fn adr0196_i12_other_languages_keep_sigpipe() {
    use mimoid::{TargetTriple, link_frontend_modules};
    use mimoid_lang_common::cli::compile_to_host_native_exe;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};

    let src = r#"module Main

let rec loop (n: int) : unit =
  if n > 0 then
    printfn "line"
    loop (n - 1)

[<EntryPoint>]
let main _ =
  loop 100000
  0
"#;
    let linked = link_frontend_modules(&compile(src)).expect("link");
    let target = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(target_arch = "aarch64") {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    };
    let dir = std::env::temp_dir().join(format!("mimoid_fs_adr0196_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let exe = dir.join("main");
    compile_to_host_native_exe(&linked, target, true, &exe).expect("compile executable");
    let mut child = Command::new(&exe)
        .stdout(Stdio::piped())
        .spawn()
        .expect("run");
    drop(child.stdout.take());
    let status = child.wait().expect("wait");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(status.signal(), Some(13), "{status:?}");
}
