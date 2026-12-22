use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, TargetTriple, compile_frontend_core, link_frontend_modules,
};
use mimoid_hs::program::{
    HaskellCompileOptions, HaskellSubsetPolicy,
    compile_base_library_module_with_parser_and_options, compile_program,
    compile_program_with_parser_and_options,
};
use mimoid_lang_common::cli::{SourceText, compile_to_host_native_exe};
use mimoid_lang_common::peghs::PeghsGrammar;
use std::fs;
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

fn compile_hs(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&[SourceText::utf8("Main.hs", src)]).expect("compile_program")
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

fn run_native_exe(mods: &[FrontendCoreModule], use_c_shim: bool) -> Vec<u8> {
    let linked = link_mods(mods);
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let kind = if use_c_shim { "shim" } else { "standalone" };
    let tmp = std::env::temp_dir().join(format!(
        "mimoid_adr0140_{kind}_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("mkdir tmp");
    let exe = tmp.join("bin");
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(512 * 1024 * 1024)
            .spawn_scoped(scope, || {
                if use_c_shim {
                    compile_to_host_native_exe(&linked, host_native_target(), true, &exe)
                        .expect("compile c-shim native exe");
                } else {
                    let out = compile_frontend_core(
                        &linked,
                        &CompileOptions {
                            optimize: true,
                            target: host_native_target(),
                            emit: EmitKind::Exe,
                            ..CompileOptions::default()
                        },
                    )
                    .expect("compile standalone native exe");
                    fs::write(&exe, &out.artifact).expect("write standalone exe");
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let mut perms = fs::metadata(&exe).expect("stat exe").permissions();
                        perms.set_mode(0o755);
                        fs::set_permissions(&exe, perms).expect("chmod exe");
                    }
                }
            })
            .expect("spawn")
            .join()
            .unwrap_or_else(|p| std::panic::resume_unwind(p));
    });
    let out =
        mimoid_lang_common::busy_exe::output(Command::new(&exe).stdin(std::process::Stdio::null()));
    let _ = fs::remove_dir_all(&tmp);
    assert!(
        out.status.success(),
        "native ({kind}) failed: status={}, stdout={:?}, stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn run_wasm_only(mods: &[FrontendCoreModule]) -> Vec<u8> {
    let linked = link_mods(mods);
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "mimoid_adr0140_wasm_{}_{}",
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
    rt_file_size(_pPtr) {{
      return -3n;
    }},
    rt_read_file_into(_pPtr, _bPtr, _maxLen) {{
      return -3n;
    }},
    rt_hget_some_into(fdBig, _bPtr, _maxLen) {{
      return Number(fdBig) === 0 ? 0n : -1n;
    }},
    rt_hput_bytes(fdBig, bPtr, lenBig) {{
      const fd = Number(fdBig);
      if (fd !== 1 && fd !== 2) return -1n;
      const len = Number(lenBig);
      if (len <= 0) return 0n;
      const p = Number(bPtr & 0xffffffffn);
      if (!p) return -1n;
      const dv = new DataView(mem.buffer);
      const bufLen = dv.getUint32(p + 8, true);
      const chunk = new Uint8Array(mem.buffer, p + 16, Math.min(len, bufLen));
      if (fd === 1) process.stdout.write(chunk);
      else process.stderr.write(chunk);
      return 0n;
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
        "wasm failed: status={}, stdout={:?}, stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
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

fn peghs_cbor_parser(grammar_src: &str, source: &str) -> Result<Vec<u8>, String> {
    static GRAMMAR: OnceLock<PeghsGrammar> = OnceLock::new();
    let g = if let Some(g) = GRAMMAR.get() {
        g
    } else {
        let loaded = PeghsGrammar::load(grammar_src, None)?;
        let _ = GRAMMAR.set(loaded);
        GRAMMAR
            .get()
            .ok_or_else(|| "failed to cache PeghsGrammar".to_owned())?
    };
    let (rc, bytes) = g.parse_raw_cbor_cst_bytes(source.as_bytes())?;
    if rc != 0 {
        return Err(format!("libpeghs parse failed with rc={rc}"));
    }
    Ok(bytes)
}

#[test]
fn adr0140_i2_bs_io_host_effects_on_demand() {
    let new_ops = [
        "rt_file_size",
        "rt_read_file_into",
        "rt_hget_some_into",
        "rt_hput_bytes",
    ];

    let plain = link_mods(&compile_hs(
        "module Main where\nmain :: IO ()\nmain = putStrLn \"ok\"\n",
    ));
    let plain_ops: Vec<&str> = plain.host_effects.iter().map(|h| h.op.as_str()).collect();
    for op in new_ops {
        assert!(
            !plain_ops.contains(&op),
            "plain program must not include {op}: {plain_ops:?}"
        );
    }

    let read_only = link_mods(&compile_hs(
        r#"module Main where
import qualified Data.ByteString as BS
main :: IO ()
main = do
  b <- BS.readFile ""
  print (BS.length b)
"#,
    ));
    let read_ops: Vec<&str> = read_only
        .host_effects
        .iter()
        .map(|h| h.op.as_str())
        .collect();
    assert!(read_ops.contains(&"rt_file_size"), "{read_ops:?}");
    assert!(read_ops.contains(&"rt_read_file_into"), "{read_ops:?}");
    assert!(!read_ops.contains(&"rt_hget_some_into"), "{read_ops:?}");
    assert!(!read_ops.contains(&"rt_hput_bytes"), "{read_ops:?}");

    let handle_only = link_mods(&compile_hs(
        r#"module Main where
import qualified Data.ByteString as BS
import System.IO (stdin, stdout)
main :: IO ()
main = do
  b <- BS.hGetSome stdin 4
  BS.hPut stdout b
"#,
    ));
    let handle_ops: Vec<&str> = handle_only
        .host_effects
        .iter()
        .map(|h| h.op.as_str())
        .collect();
    assert!(!handle_ops.contains(&"rt_file_size"), "{handle_ops:?}");
    assert!(!handle_ops.contains(&"rt_read_file_into"), "{handle_ops:?}");
    assert!(handle_ops.contains(&"rt_hget_some_into"), "{handle_ops:?}");
    assert!(handle_ops.contains(&"rt_hput_bytes"), "{handle_ops:?}");
}

#[test]
fn adr0140_i3_native_bs_read_file_and_handle_io() {
    let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "mimoid_adr0140_files_{}_{}",
        std::process::id(),
        seq
    ));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).expect("mkdir tmp");
    let empty_file = tmp.join("empty.bin");
    let bin_file = tmp.join("data.bin");
    let missing_file = tmp.join("missing.bin");
    let denied_file = tmp.join("denied.bin");
    fs::write(&empty_file, b"").expect("write empty");
    fs::write(&bin_file, [0x00u8, 0x41u8, 0xFFu8, 0x42u8]).expect("write bin");
    fs::write(&denied_file, b"secret").expect("write denied");

    #[cfg(unix)]
    let check_perm = !is_root();
    #[cfg(not(unix))]
    let check_perm = false;
    #[cfg(unix)]
    if check_perm {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&denied_file).expect("stat").permissions();
        perms.set_mode(0o000);
        fs::set_permissions(&denied_file, perms).expect("chmod 000");
    }

    let src = format!(
        r#"module Main where
import Control.Exception (IOException, try)
import qualified Data.ByteString as BS
import System.IO (stdin, stdout)
import System.IO.Error (isDoesNotExistError, isPermissionError)

tagErr :: Either IOException BS.ByteString -> String
tagErr (Right b) = "R:" ++ show (BS.unpack b)
tagErr (Left e) =
  if isDoesNotExistError e
    then "DNE"
    else if isPermissionError e
      then "PERM"
      else "OTHER"

main :: IO ()
main = do
  e <- BS.readFile {empty_p}
  print (BS.length e)
  b <- BS.readFile {bin_p}
  print (BS.unpack b)
  rMissing <- try (BS.readFile {missing_p}) :: IO (Either IOException BS.ByteString)
  putStrLn (tagErr rMissing)
  rEmpty <- try (BS.readFile "") :: IO (Either IOException BS.ByteString)
  putStrLn (tagErr rEmpty)
  rNul <- try (BS.readFile "a\0b") :: IO (Either IOException BS.ByteString)
  putStrLn (tagErr rNul)
  rLong <- try (BS.readFile ('/' : replicate 4100 'a')) :: IO (Either IOException BS.ByteString)
  putStrLn (tagErr rLong)
  rDenied <- if {check_perm}
    then try (BS.readFile {denied_p}) :: IO (Either IOException BS.ByteString)
    else return (Left (error "unused"))
  if {check_perm} then putStrLn (tagErr rDenied) else putStrLn "PERM"
  g0 <- BS.hGetSome stdin 0
  gNeg <- BS.hGetSome stdin (-1)
  gEof <- BS.hGetSome stdin 16
  print (BS.length g0, BS.length gNeg, BS.length gEof)
  BS.hPut stdout (BS.pack [0x41, 0x00, 0x42])
"#,
        empty_p = hs_str_lit(&empty_file.to_string_lossy()),
        bin_p = hs_str_lit(&bin_file.to_string_lossy()),
        missing_p = hs_str_lit(&missing_file.to_string_lossy()),
        denied_p = hs_str_lit(&denied_file.to_string_lossy()),
        check_perm = if check_perm { "True" } else { "False" },
    );

    let mods = compile_hs(&src);
    let expected = b"0\n[0,65,255,66]\nDNE\nDNE\nDNE\nOTHER\nPERM\n(0,0,0)\nA\x00B".to_vec();

    let standalone_out = run_native_exe(&mods, false);
    assert_eq!(
        standalone_out,
        expected,
        "standalone mismatch: {:?}",
        String::from_utf8_lossy(&standalone_out)
    );

    let shim_out = run_native_exe(&mods, true);
    assert_eq!(
        shim_out,
        expected,
        "c-shim mismatch: {:?}",
        String::from_utf8_lossy(&shim_out)
    );

    #[cfg(unix)]
    if check_perm {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&denied_file).expect("stat").permissions();
        perms.set_mode(0o644);
        fs::set_permissions(&denied_file, perms).expect("chmod 644");
    }
    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn adr0140_i4_wasm32_bs_io_fallback() {
    let src = r#"module Main where
import Control.Exception (IOException, try)
import qualified Data.ByteString as BS
import System.IO (stdin, stdout)
import System.IO.Error (isPermissionError)

main :: IO ()
main = do
  r <- try (BS.readFile "/tmp/x") :: IO (Either IOException BS.ByteString)
  case r of
    Left e -> if isPermissionError e then putStrLn "PERM" else putStrLn "UNSUP"
    Right _ -> putStrLn "OK"
  g <- BS.hGetSome stdin 16
  print (BS.length g)
  BS.hPut stdout (BS.pack [104, 105])
"#;
    let out = run_wasm_only(&compile_hs(src));
    assert_eq!(out, b"UNSUP\n0\nhi");
}

#[test]
fn adr0140_i5_compile_base_library_module_api() {
    let opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        external_symbols: Vec::new(),
        ..HaskellCompileOptions::default()
    };

    let dir_out = compile_base_library_module_with_parser_and_options(
        "System.Directory",
        &opts,
        &peghs_cbor_parser,
    )
    .expect("System.Directory should compile with is_lib: true");
    assert_eq!(dir_out.interface.module_name, "System.Directory");
    assert!(
        dir_out
            .interface
            .exports
            .iter()
            .any(|e| e.name == "doesFileExist")
    );
    assert!(
        dir_out
            .interface
            .exports
            .iter()
            .any(|e| e.name == "pathIsSymbolicLink")
    );

    let missing_err = compile_base_library_module_with_parser_and_options(
        "No.Such.Module",
        &opts,
        &peghs_cbor_parser,
    )
    .expect_err("unknown base library module should fail");
    assert_eq!(missing_err, "unknown base library module 'No.Such.Module'");

    let user_src = SourceText::utf8(
        "Bad.hs",
        r#"module Bad where
prim'doesFileExist :: String -> IO Int
prim'doesFileExist _ = return 0
"#,
    );
    let reserved_err =
        compile_program_with_parser_and_options(&[user_src], &opts, &peghs_cbor_parser)
            .expect_err("user source declaring prim'* must be rejected");
    assert!(
        reserved_err.contains("reserved name 'prim'doesFileExist'"),
        "unexpected error: {reserved_err}"
    );
}
