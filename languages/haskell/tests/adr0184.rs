//! ADR 0184: `foreign import` and `foreign export` through generated C. The expected output
//! in `ffi/*.out` is that of GHC 9.10.3 for the same Haskell and C.
#![cfg(feature = "peghs")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

use mimoid_hs::ffi::{CAbiClass, ForeignEntity};
use mimoid_hs::program::{HaskellCompileOptions, HaskellCompileOutput, compile_program_to_output};

fn ffi_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/ffi")
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0184_{}_{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn mimoid_hs(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .args(args)
        .output()
        .unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Compiles `ffi/<name>.hs` with `ffi/ffi.c` and runs it.
fn run(name: &str, extra: &[&str]) -> Output {
    let ffi = ffi_dir();
    let dir = temp_dir(name);
    let exe = dir.join("main");
    let source = ffi.join(format!("{name}.hs"));
    let c = ffi.join("ffi.c");
    let mut args: Vec<&str> = vec![
        source.to_str().unwrap(),
        "-o",
        exe.to_str().unwrap(),
        "--c-source",
        c.to_str().unwrap(),
        "--c-include",
        ffi.to_str().unwrap(),
    ];
    args.extend(extra);
    let built = mimoid_hs(&args);
    assert!(built.status.success(), "{name}: {}", text(&built.stderr));
    // The heap of mimoid is not one that the leak check of AddressSanitizer knows.
    let out = Command::new(&exe)
        .env("ASAN_OPTIONS", "detect_leaks=0")
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
    out
}

/// The lines that `ffi/<name>.hs` prints and the lines of `ffi/<name>.out`. It runs once for
/// all the tests that look at a part of them, from the first line to before the second.
struct Lines(
    &'static str,
    &'static [&'static str],
    OnceLock<[Vec<String>; 2]>,
);

impl Lines {
    fn assert_like_ghc(&self, ranges: impl IntoIterator<Item = (usize, usize)>) {
        let Lines(name, extra, cell) = self;
        let [got, want] = cell.get_or_init(|| {
            let out = run(name, extra);
            assert_eq!(out.status.code(), Some(0), "{name}: {}", text(&out.stderr));
            let want = std::fs::read_to_string(ffi_dir().join(format!("{name}.out"))).unwrap();
            [text(&out.stdout), want].map(|t| t.lines().map(str::to_owned).collect())
        });
        assert_eq!(got.len(), want.len(), "{name}: {got:#?}");
        for (from, to) in ranges {
            assert_eq!(got[from..to], want[from..to], "{name}");
        }
    }
}

static VALUES: Lines = Lines("Values", &[], OnceLock::new());
static CALLS: Lines = Lines("Calls", &[], OnceLock::new());
static FINALIZERS: Lines = Lines("Finalizers", &[], OnceLock::new());
/// The C has AddressSanitizer (A2), which fails at a wrong address, a use after `free`, and a
/// second `free`.
static MEMORY: Lines = Lines(
    "Memory",
    &["--link-arg", "-fsanitize=address"],
    OnceLock::new(),
);

fn compile(source: &str) -> Result<HaskellCompileOutput, String> {
    compile_program_to_output(
        &[(PathBuf::from("Main.hs"), source.to_owned())],
        &[],
        &HaskellCompileOptions::default(),
    )
}

#[test]
fn adr0184_i1_values_round_trip() {
    VALUES.assert_like_ghc([(0, 27)]);
}

/// The program calls C, has an instance of `Binary` through `Generic` and uses `STM`, and each of
/// these changes the text of another library module.
#[test]
fn adr0184_i1_program_with_other_library_forms() {
    let out = run("Forms", &[]);
    assert_eq!(text(&out.stderr), "");
    assert_eq!(text(&out.stdout), include_str!("ffi/Forms.out"));
}

#[test]
fn adr0184_i2_io_calls_happen_in_order() {
    CALLS.assert_like_ghc([(0, 1)]);
}

#[test]
fn adr0184_i3_pure_calls_are_shared() {
    CALLS.assert_like_ghc([(1, 3)]);
}

#[test]
fn adr0184_i4_callbacks_preserve_the_outer_computation() {
    CALLS.assert_like_ghc([(3, 7)]);
}

#[test]
fn adr0184_i12_errno_is_saved() {
    CALLS.assert_like_ghc([(7, 9)]);
}

#[test]
fn adr0184_i5_uncaught_exception_in_export_aborts() {
    let out = run("Aborts", &[]);
    assert_eq!(out.status.code(), Some(70), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "");
    assert!(text(&out.stderr).contains("uncaught exception"));
}

#[test]
fn adr0184_i4_callback_from_another_thread_aborts() {
    let out = run("Thread", &[]);
    assert_eq!(out.status.code(), Some(70), "{}", text(&out.stderr));
    assert!(text(&out.stderr).contains("another thread"));
}

#[test]
fn adr0184_i6_finalizers_run_once() {
    FINALIZERS.assert_like_ghc([(0, 7)]);
}

#[test]
fn adr0184_i9_raw_addresses_round_trip() {
    MEMORY.assert_like_ghc([(0, 3), (4, 5), (14, 15)]);
}

#[test]
fn adr0184_i10_managed_bytes_stay_alive_across_callbacks() {
    MEMORY.assert_like_ghc([(3, 4), (10, 14)]);
}

#[test]
fn adr0184_i11_pointer_cells_are_shared_with_c() {
    MEMORY.assert_like_ghc([(5, 10), (15, 20)]);
}

/// The names of the library that only a program with `foreign` declarations has do not reach
/// one without them.
#[test]
fn adr0184_i7_output_without_ffi_is_unchanged() {
    let source = "module Main where\nimport Foreign.Ptr\nimport Foreign.Marshal.Alloc\n\
                  import Foreign.Storable\nmain :: IO ()\n\
                  main = allocaBytes 8 (\\p -> poke p (7 :: Int) >> peek p >>= print)\n";
    let out = compile(source).unwrap();
    assert_eq!(out.ffi, None);
    let ops: Vec<&str> = out
        .core
        .host_effects
        .iter()
        .map(|h| h.op.as_str())
        .collect();
    assert!(
        ops.iter().all(|op| !op.starts_with("mimoid_ffi")),
        "{ops:?}"
    );

    // Memory that Haskell reads and writes needs no C either.
    let marshal = std::fs::read_to_string(ffi_dir().join("marshal.hs")).unwrap();
    assert_eq!(compile(&marshal).unwrap().ffi, None);
    let out = run("marshal", &[]);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let want = std::fs::read_to_string(ffi_dir().join("marshal.out")).unwrap();
    assert_eq!(text(&out.stdout), want);

    // The C types need no C by themselves.
    let types = "module Main where\nimport Foreign.C.Types\nmain :: IO ()\n\
                 main = print (fromIntegral (300 :: Int) :: CUChar)\n";
    assert_eq!(compile(types).unwrap().ffi, None);
}

#[test]
fn adr0184_i8_unsupported_declarations_are_errors() {
    let cases = [
        (
            "foreign import ccall \"wrapper\" mk :: IO () -> IO (FunPtr (IO ()))",
            "foreign import \"wrapper\" is not supported (ADR 0184)",
        ),
        (
            "foreign import ccall \"dynamic\" call :: FunPtr (IO ()) -> IO ()",
            "foreign import \"dynamic\" is not supported (ADR 0184)",
        ),
        (
            "foreign import prim \"stg_x\" x :: Int -> Int",
            "foreign import \"prim\" is not supported (ADR 0184)",
        ),
        (
            "foreign import ccall \"open\" c_open :: Text -> IO Int",
            "foreign import c_open: type Text cannot be passed to C (ADR 0184)",
        ),
        (
            "data Box = Box Int\nforeign import ccall \"f\" f :: Box -> Int",
            "foreign import f: type Box cannot be passed to C (ADR 0184)",
        ),
        (
            "foreign import ccall \"f\" f :: Any -> Int",
            "foreign import f: type Any cannot be passed to C (ADR 0184)",
        ),
        (
            "foreign import ccall \"two words\" f :: Int",
            "foreign import f: bad entity string \"two words\"",
        ),
        (
            "foreign export ccall \"same\" a :: Int\nforeign export ccall \"same\" b :: Int\n\
             a, b :: Int\na = 1\nb = 2",
            "foreign export same is defined twice",
        ),
    ];
    for (decl, want) in cases {
        let source = format!(
            "module Main where\nimport Data.Text (Text)\nimport Foreign.Ptr\n\
             import GHC.Exts (Any)\n{decl}\nmain :: IO ()\nmain = pure ()\n"
        );
        let err = compile(&source).map(|_| ()).expect_err(decl);
        assert!(err.contains(want), "{decl}\n{err}");
    }
}

#[test]
fn adr0184_i8_wasm_is_an_error() {
    let dir = temp_dir("wasm");
    let source = dir.join("Main.hs");
    std::fs::write(
        &source,
        "module Main where\nforeign import ccall \"open\" c_open :: Int -> IO Int\n\
         main :: IO ()\nmain = c_open 1 >>= print\n",
    )
    .unwrap();
    let out = dir.join("main.wasm");
    let r = mimoid_hs(&[
        source.to_str().unwrap(),
        "-o",
        out.to_str().unwrap(),
        "--target",
        "wasm32-wasip1",
    ]);
    let err = text(&r.stderr);
    let want = "foreign import c_open: C functions are not supported for wasm32-wasip1 (ADR 0184)";
    assert_eq!(r.status.code(), Some(1));
    assert!(err.contains(want), "{err}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The API gives the C and the declarations, and `--emit staticlib` writes the C next to the
/// library.
#[test]
fn adr0184_a1_api_and_ffi_directory() {
    let source = "module Main where\nimport Foreign.C.Types\nimport Foreign.C.String\n\
        foreign import capi unsafe \"sys/file.h flock\" c_flock :: CInt -> CInt -> IO CInt\n\
        foreign import ccall \"&hs_len\" lenPtr :: FunPtr (CString -> IO CSize)\n\
        foreign export ccall \"hs_len\" len :: CString -> IO CSize\n\
        len :: CString -> IO CSize\nlen s = fmap (fromIntegral . length) (peekCString s)\n\
        main :: IO ()\nmain = pure ()\n"
        .replace(
            "import Foreign.C.Types",
            "import Foreign.C.Types\nimport Foreign.Ptr",
        );
    let ffi = compile(&source).unwrap().ffi.unwrap();
    let flock = ffi
        .imports
        .iter()
        .find(|i| {
            i.entity
                == ForeignEntity::CapiCall {
                    header: Some("sys/file.h".to_owned()),
                    name: "flock".to_owned(),
                }
        })
        .unwrap();
    assert_eq!(flock.params.len(), 2);
    assert_eq!(flock.params[0].spelling, "int");
    assert_eq!(flock.params[0].class, CAbiClass::Signed);
    let [export] = ffi.exports.as_slice() else {
        panic!("{:?}", ffi.exports);
    };
    assert_eq!(export.c_name, "hs_len");
    assert_eq!(export.params[0].spelling, "char *");
    assert_eq!(export.result.as_ref().unwrap().spelling, "size_t");
    let units: Vec<&str> = ffi.c_sources.iter().map(|(n, _)| n.as_str()).collect();
    for unit in [
        "mimoid_ffi.c",
        "Main.capi.c",
        "Main.ccall.c",
        "Main.export.c",
    ] {
        assert!(units.contains(&unit), "{units:?}");
    }

    let dir = temp_dir("api");
    let hs = dir.join("Main.hs");
    std::fs::write(&hs, source).unwrap();
    let lib = dir.join("libmain.a");
    let r = mimoid_hs(&[
        hs.to_str().unwrap(),
        "-o",
        lib.to_str().unwrap(),
        "--emit",
        "staticlib",
    ]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    for unit in units {
        assert!(dir.join("libmain.a.ffi").join(unit).exists(), "{unit}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A shared library with an exported function, called from a C program.
#[test]
fn adr0184_a1_shared_library() {
    let dir = temp_dir("shared");
    let hs = dir.join("Lib.hs");
    std::fs::write(
        &hs,
        "module Lib where\nimport Foreign.C.Types\n\
         foreign import ccall \"abs\" c_abs :: CInt -> CInt\n\
         foreign export ccall hs_named :: CInt -> IO CInt\n\
         hs_named :: CInt -> IO CInt\nhs_named n = pure (c_abs n + 1)\n",
    )
    .unwrap();
    let lib = dir.join("libhs.so");
    let r = mimoid_hs(&[
        hs.to_str().unwrap(),
        "-o",
        lib.to_str().unwrap(),
        "--emit",
        "sharedlib",
    ]);
    assert!(r.status.success(), "{}", text(&r.stderr));
    let c = dir.join("main.c");
    std::fs::write(
        &c,
        "extern int hs_named(int);\nint main(void) { return hs_named(-6); }\n",
    )
    .unwrap();
    let exe = dir.join("main");
    let cc = Command::new("cc")
        .args([&c, &lib])
        .arg("-o")
        .arg(&exe)
        .arg(format!("-Wl,-rpath,{}", dir.display()))
        .output()
        .unwrap();
    assert!(cc.status.success(), "{}", text(&cc.stderr));
    let out = Command::new(&exe).output().unwrap();
    assert_eq!(out.status.code(), Some(7), "{}", text(&out.stderr));
    let _ = std::fs::remove_dir_all(dir);
}

/// A read, a write or a copy that is not all in the bytes of Haskell that an address refers to
/// stops the program, with C and without it. The bytes of C have no known length.
#[test]
fn adr0184_i10_nothing_outside_the_managed_bytes_is_used() {
    let bounds = std::fs::read_to_string(ffi_dir().join("bounds.hs")).unwrap();
    assert_eq!(compile(&bounds).unwrap().ffi, None);
    for name in ["bounds", "bounds_c"] {
        let out = run(name, &[]);
        assert!(out.status.success(), "{name}: {}", text(&out.stderr));
        let want = std::fs::read_to_string(ffi_dir().join(format!("{name}.out"))).unwrap();
        assert_eq!(text(&out.stdout), want, "{name}");
    }
}

/// A3: the declarations of golem and peg-hs, without the 9 of the modules that only wasm
/// builds. Each C function has a call or its address in the C, and each export a definition.
#[test]
fn adr0184_a3_declarations_of_golem_have_c() {
    let mut total = 0;
    for (name, count) in [
        ("CLib", 5),
        ("Driver", 5),
        ("Embed", 19),
        ("Font", 39),
        ("FontLicense", 2),
        ("Plugin", 7),
        ("Specimen", 1),
        ("Watchdog", 5),
    ] {
        let path = ffi_dir().join("golem").join(format!("{name}.hs"));
        let source = std::fs::read_to_string(path).unwrap();
        let ffi = compile(&source)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .ffi
            .unwrap();
        // The entity is the first string of a declaration, and the name is its last word.
        let names: Vec<&str> = source
            .split("\nforeign ")
            .skip(1)
            .map(|d| d.split('"').nth(1).unwrap())
            .map(|e| e.split(' ').next_back().unwrap().trim_start_matches('&'))
            .collect();
        assert_eq!(names.len(), count, "{name}");
        total += names.len();
        let c: String = ffi
            .c_sources
            .iter()
            .filter(|(unit, _)| unit.starts_with(name))
            .map(|(_, c)| c.as_str())
            .collect();
        for f in names {
            assert!(c.contains(f), "{name}: no C for {f}");
        }
    }
    assert_eq!(total, 83);
}

/// A8: with C in the program, `mallocBytes` gives C memory, and the bytes are those of GHC.
/// `PEG_HS_SRC` is a clone of peg-hs; without it or one where ghq puts it, nothing is checked.
#[test]
fn adr0184_a8_cbor_direct_writes_the_bytes_of_ghc() {
    let peg_hs = std::env::var_os("PEG_HS_SRC").map_or_else(
        || PathBuf::from("/Users/tett23/repositories/src/github.com/tett23/peg-hs"),
        PathBuf::from,
    );
    let src = peg_hs.join("packages/peg-runtime/src/Peg/Runtime");
    if !src.is_dir() {
        eprintln!("skipped: {} is not there", src.display());
        return;
    }
    let dir = temp_dir("cbor");
    let exe = dir.join("main");
    let mut args = vec![ffi_dir().join("CborDirect.hs")];
    for module in [
        "Position",
        "Internal",
        "Json",
        "Syntax",
        "Cbor",
        "Cbor/Direct",
    ] {
        args.push(src.join(format!("{module}.hs")));
    }
    args.extend(["-o".into(), exe.clone()]);
    let args: Vec<&str> = args.iter().map(|a| a.to_str().unwrap()).collect();
    let built = mimoid_hs(&args);
    assert!(built.status.success(), "{}", text(&built.stderr));
    let out = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_dir_all(dir);
    assert!(out.status.success(), "{}", text(&out.stderr));
    let want = std::fs::read_to_string(ffi_dir().join("CborDirect.out")).unwrap();
    assert_eq!(text(&out.stdout), want);
}
