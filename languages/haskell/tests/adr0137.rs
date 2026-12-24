use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, TargetTriple, compile_frontend_core, link_frontend_modules,
};
use mimoid_hs::program::{
    BASE_LIBRARY, HaskellCompileOptions, HaskellSubsetPolicy, compile_program,
    compile_program_with_options,
};
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe};
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::fs;
use std::os::unix::fs as unix_fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn compile_hs(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile_program")
}

fn compile_hs_strict(src: &str) -> FrontendCoreModule {
    compile_program_with_options(
        &[SourceText::utf8("Main.hs", src)],
        &HaskellCompileOptions {
            policy: HaskellSubsetPolicy::StrictHaskell2010,
            external_symbols: Vec::new(),
            ..HaskellCompileOptions::default()
        },
    )
    .expect("compile_program_with_options(StrictHaskell2010)")
    .core
}

fn link_mods(mods: &[FrontendCoreModule]) -> FrontendCoreModule {
    if mods.len() == 1 {
        mods[0].clone()
    } else {
        link_frontend_modules(mods).expect("link frontend modules")
    }
}

fn host_native_target() -> TargetTriple {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else {
        TargetTriple::X86_64UnknownLinuxGnu
    }
}

fn run_native_only(mods: &[FrontendCoreModule]) -> String {
    let linked = link_mods(mods);
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp =
        std::env::temp_dir().join(format!("mimoid_adr0137_nat_{}_{}", std::process::id(), seq));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("mkdir tmp");
    let exe = tmp.join("bin");
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 * 1024 * 1024)
            .spawn_scoped(scope, || {
                compile_to_host_native_exe(&linked, host_native_target(), true, &exe)
                    .expect("compile native exe");
            })
            .expect("spawn")
            .join()
            .unwrap_or_else(|p| std::panic::resume_unwind(p));
    });
    let out = mimoid_lang_common::busy_exe::output(&mut Command::new(&exe));
    let _ = fs::remove_dir_all(&tmp);
    assert!(
        out.status.success(),
        "native failed: status={}, stdout={}, stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf8 stdout")
}

fn run_wasm_only(mods: &[FrontendCoreModule]) -> String {
    let linked = link_mods(mods);
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "mimoid_adr0137_wasm_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("mkdir tmp");
    let wasm_out = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 * 1024 * 1024)
            .spawn_scoped(scope, || {
                compile_frontend_core(
                    &linked,
                    &CompileOptions {
                        optimize: true,
                        target: TargetTriple::Wasm32UnknownUnknown,
                        emit: EmitKind::StaticLib,
                        ..CompileOptions::default()
                    },
                )
                .expect("compile wasm")
            })
            .expect("spawn")
            .join()
            .unwrap_or_else(|p| std::panic::resume_unwind(p))
    });
    let wasm_path = tmp.join("mod.wasm");
    let js_path = tmp.join("run.mjs");
    fs::write(&wasm_path, &wasm_out.artifact).expect("write wasm");
    let wasm_lit = format!("{:?}", wasm_path.to_string_lossy());
    let js_src = format!(
        r#"import fs from 'node:fs';
const bytes = fs.readFileSync({wasm_lit});
let mem = null;
const dec = new TextDecoder('utf-8');
function readStr(ptrBig) {{
  const p = Number(ptrBig & 0xffffffffn);
  if (!p) return "";
  const dv = new DataView(mem.buffer);
  const len = dv.getUint32(p + 8, true);
  return dec.decode(new Uint8Array(mem.buffer, p + 16, len));
}}
const imports = {{
  golem_host: {{
    rt_putstr(sPtr) {{
      process.stdout.write(readStr(sPtr));
      return 0n;
    }},
    rt_does_file_exist(_pPtr) {{
      return 0n;
    }},
    rt_path_is_symlink(_pPtr) {{
      return -3n;
    }},
    rt_hput_bytes(_fd, _bPtr, _len) {{
      return -1n;
    }}
  }}
}};
const {{ instance }} = await WebAssembly.instantiate(bytes, imports);
mem = instance.exports.memory;
const rc = instance.exports['mimoid_entry']();
if ((typeof rc === 'bigint' && rc !== 0n) || (typeof rc === 'number' && rc !== 0)) {{
  process.exit(Number(rc));
}}
"#
    );
    fs::write(&js_path, js_src).expect("write run.mjs");
    let out = Command::new("node")
        .arg(&js_path)
        .output()
        .expect("run node");
    let _ = fs::remove_dir_all(&tmp);
    assert!(
        out.status.success(),
        "wasm failed: status={}, stdout={}, stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf8 stdout")
}

fn hs_str_lit(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\0' => out.push_str("\\0"),
            '\n' => out.push_str("\\n"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn is_root() -> bool {
    Command::new("id")
        .arg("-u")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .is_some_and(|s| s.trim() == "0")
}

#[test]
fn adr0137_i1_base_library_registration_and_compile() {
    assert!(
        BASE_LIBRARY
            .iter()
            .any(|(name, _)| *name == "System.Directory")
    );
    assert!(
        BASE_LIBRARY
            .iter()
            .any(|(name, _)| *name == "System.IO.Error")
    );

    let src = r#"
module Main where

import Control.Exception (IOException, try)
import System.Directory (doesFileExist, pathIsSymbolicLink)
import System.IO.Error (IOError, IOErrorType (..), ioError, isDoesNotExistError, isPermissionError, mkIOError)

checkErr :: IOError -> Bool
checkErr e = isPermissionError e || isDoesNotExistError e

main :: IO ()
main = do
  let e = mkIOError PermissionError "denied" Nothing Nothing
  _ <- try (ioError e) :: IO (Either IOException ())
  _ <- doesFileExist ""
  _ <- try (pathIsSymbolicLink "") :: IO (Either IOException Bool)
  print (checkErr e)
"#;
    let core = compile_hs_strict(src);
    assert!(!core.funcs.is_empty());
}

#[test]
fn adr0137_i2_host_effects_emitted_only_when_used() {
    let plain = link_mods(&compile_hs(
        "module Main where\nmain :: IO ()\nmain = putStrLn \"ok\"\n",
    ));
    let plain_ops: Vec<&str> = plain.host_effects.iter().map(|h| h.op.as_str()).collect();
    // The handler of a program with `main` writes uncaught exceptions with rt_hput_bytes
    // (ADR 0190).
    assert_eq!(plain_ops, vec!["rt_putstr", "rt_hput_bytes"]);

    let exist_only = link_mods(&compile_hs(
        "module Main where\nimport System.Directory (doesFileExist)\nmain :: IO ()\nmain = doesFileExist \"\" >>= print\n",
    ));
    let exist_ops: Vec<&str> = exist_only
        .host_effects
        .iter()
        .map(|h| h.op.as_str())
        .collect();
    assert_eq!(
        exist_ops,
        vec!["rt_putstr", "rt_does_file_exist", "rt_hput_bytes"]
    );

    let sym_only = link_mods(&compile_hs(
        "module Main where\nimport System.Directory (pathIsSymbolicLink)\nimport Control.Exception (IOException, try)\nmain :: IO ()\nmain = (try (pathIsSymbolicLink \"\") :: IO (Either IOException Bool)) >>= \\r -> case r of { Left _ -> putStrLn \"L\"; Right b -> print b }\n",
    ));
    let sym_ops: Vec<&str> = sym_only
        .host_effects
        .iter()
        .map(|h| h.op.as_str())
        .collect();
    assert_eq!(
        sym_ops,
        vec!["rt_putstr", "rt_path_is_symlink", "rt_hput_bytes"]
    );
}

#[cfg(unix)]
#[test]
fn adr0137_i3_native_filesystem_queries() {
    use std::os::unix::fs::PermissionsExt;

    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp =
        std::env::temp_dir().join(format!("mimoid_adr0137_fs_{}_{}", std::process::id(), seq));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("create fs test dir");

    let reg = tmp.join("regular.txt");
    fs::write(&reg, "hello").expect("write regular file");
    let sub = tmp.join("subdir");
    fs::create_dir(&sub).expect("create subdir");
    let missing = tmp.join("missing.txt");
    let link_to_file = tmp.join("link_to_file");
    unix_fs::symlink(&reg, &link_to_file).expect("symlink to file");
    let broken_link = tmp.join("broken_link");
    unix_fs::symlink(&missing, &broken_link).expect("broken symlink");
    let nul_path = format!("{}/bad\0name", tmp.display());

    let locked_dir = tmp.join("locked");
    fs::create_dir(&locked_dir).expect("create locked dir");
    let locked_file = locked_dir.join("secret");
    fs::write(&locked_file, "x").expect("write secret");
    let check_perm = !is_root();
    if check_perm {
        fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o000))
            .expect("chmod 000 locked dir");
    }

    let path_str = |p: &Path| hs_str_lit(&p.to_string_lossy());
    let perm_check_hs = if check_perm {
        format!(
            "  rPerm <- try (pathIsSymbolicLink {}) :: IO (Either IOException Bool)\n  print (case rPerm of {{ Left e -> isPermissionError e; Right _ -> False }})\n",
            path_str(&locked_file)
        )
    } else {
        "  print True\n".to_owned()
    };

    let src = format!(
        r#"module Main where

import Control.Exception (IOException, try)
import System.Directory (doesFileExist, pathIsSymbolicLink)
import System.IO.Error (isDoesNotExistError, isPermissionError)

main :: IO ()
main = do
  doesFileExist {reg} >>= print
  doesFileExist {link_file} >>= print
  doesFileExist {sub} >>= print
  doesFileExist {missing} >>= print
  doesFileExist {broken} >>= print
  doesFileExist "" >>= print
  doesFileExist {nul} >>= print
  pathIsSymbolicLink {link_file} >>= print
  pathIsSymbolicLink {broken} >>= print
  pathIsSymbolicLink {reg} >>= print
  pathIsSymbolicLink {sub} >>= print
  rMiss <- try (pathIsSymbolicLink {missing}) :: IO (Either IOException Bool)
  print (case rMiss of {{ Left e -> isDoesNotExistError e; Right _ -> False }})
  rNul <- try (pathIsSymbolicLink {nul}) :: IO (Either IOException Bool)
  print (case rNul of {{ Left e -> isDoesNotExistError e; Right _ -> False }})
{perm_check_hs}"#,
        reg = path_str(&reg),
        link_file = path_str(&link_to_file),
        sub = path_str(&sub),
        missing = path_str(&missing),
        broken = path_str(&broken_link),
        nul = hs_str_lit(&nul_path),
    );

    let mods = compile_hs(&src);
    let stdout = run_native_only(&mods);

    if check_perm {
        let _ = fs::set_permissions(&locked_dir, fs::Permissions::from_mode(0o700));
    }
    let _ = fs::remove_dir_all(&tmp);

    assert_eq!(
        stdout,
        "True\nTrue\nFalse\nFalse\nFalse\nFalse\nFalse\nTrue\nTrue\nFalse\nFalse\nTrue\nTrue\nTrue\n"
    );
}

#[test]
fn adr0137_i4_io_error_predicates_and_wasm32_fallback() {
    let pure_src = r#"module Main where

import Control.Exception (IOException, try)
import System.IO.Error (IOError, IOErrorType (..), ioError, isDoesNotExistError, isPermissionError, mkIOError)

main :: IO ()
main = do
  let ePerm = mkIOError PermissionError "denied" Nothing (Just "a.txt")
  let eMiss = mkIOError DoesNotExistError "missing" Nothing (Just "b.txt")
  let eUnsup = mkIOError UnsupportedOperation "unsupported" Nothing Nothing
  let eUser = mkIOError UserError "user" Nothing Nothing
  print (isPermissionError ePerm)
  print (isPermissionError eMiss)
  print (isPermissionError eUnsup)
  print (isPermissionError eUser)
  print (isDoesNotExistError eMiss)
  print (isDoesNotExistError ePerm)
  r <- try (ioError ePerm) :: IO (Either IOException Int)
  case r of
    Left e -> print (isPermissionError (e :: IOError))
    Right _ -> print False
"#;
    let pure_mods = compile_hs(pure_src);
    assert_e2e_wasm_and_native(&pure_mods, "True\nFalse\nFalse\nFalse\nTrue\nFalse\nTrue\n");

    let wasm_fs_src = r#"module Main where

import Control.Exception (IOException, try)
import System.Directory (doesFileExist, pathIsSymbolicLink)
import System.IO.Error (isDoesNotExistError, isPermissionError)

main :: IO ()
main = do
  doesFileExist "/tmp" >>= print
  r <- try (pathIsSymbolicLink "/tmp") :: IO (Either IOException Bool)
  case r of
    Left e -> do
      print (isPermissionError e)
      print (isDoesNotExistError e)
      putStrLn "unsupported"
    Right _ -> putStrLn "unexpected-right"
"#;
    let wasm_fs_mods = compile_hs(wasm_fs_src);
    let wasm_out = run_wasm_only(&wasm_fs_mods);
    assert_eq!(wasm_out, "False\nFalse\nFalse\nunsupported\n");
}
