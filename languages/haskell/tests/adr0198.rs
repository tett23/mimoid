//! Root ADR 0198: a Haskell `ByteString` is a part of a byte string. The files in
//! `fixtures/adr0198` have the output of GHC 9.10.3 (text 2.1.3, bytestring 0.12.2.0).
#![cfg(feature = "peghs")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr as E, FrontendFunc, PrimOp};
use mimoid::{CompileOptions, EmitKind, TargetTriple, ValType, compile_frontend_core};
use mimoid_hs::program::{
    HaskellCompileOptions, compile_base_library_module_with_parser_and_options, compile_program,
    compile_program_with_exports, compile_program_with_options,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_wasip1};
use mimoid_lang_common::ir::{
    app, call_closure, case_expr, closure, ctor_hash, if_else, int, let_in, make_con, p1, p2,
    rt_putstr, rt_putstr_host_effect, simple_fn, str_lit, try_catch, unit, var,
};
use mimoid_lang_common::peghs::PeghsGrammar;

fn host_target() -> Option<TargetTriple> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Some(TargetTriple::Aarch64AppleDarwin),
        ("linux", "aarch64") => Some(TargetTriple::Aarch64UnknownLinuxGnu),
        ("linux", "x86_64") => Some(TargetTriple::X86_64UnknownLinuxGnu),
        _ => None,
    }
}

fn fixture(name: &str) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/adr0198");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn source(text: &str) -> [SourceText; 1] {
    [SourceText::utf8("Main.hs", text)]
}

/// Compiles a program for a host, which is a `mimoid_entry` that runs `steps`.
fn with_host(
    mut core: FrontendCoreModule,
    steps: Vec<E>,
    funcs: Vec<FrontendFunc>,
) -> Vec<FrontendCoreModule> {
    let body = steps
        .into_iter()
        .rev()
        .fold(int(0), |rest, step| let_in("_step", step, rest));
    core.funcs.extend(funcs);
    // `line` calls it. The module of a Haskell program only declares the effects that it uses.
    core.host_effects.push(rt_putstr_host_effect());
    let mut entry = simple_fn("mimoid_entry", true, Vec::new(), body);
    entry.ret_type = mimoid::frontend_ir::FrontendValType::Scalar;
    core.funcs.push(entry);
    vec![core]
}

/// Checks the output on wasm32-unknown-unknown, natively, and on wasm32-wasip1 (A3).
fn same_everywhere(mods: &[FrontendCoreModule], expected: &str) {
    assert_e2e_wasm_and_native(mods, expected);
    assert_wasip1(mods, expected);
}

fn line(bytes: E) -> E {
    let_in("_l", rt_putstr(bytes), rt_putstr(str_lit("\n")))
}

fn alt(name: &str, fields: &[&str], body: E) -> mimoid::frontend_ir::FrontendAlt {
    let tag = match name {
        "_Tuple2" => 105,
        "Cons" => 101,
        _ => ctor_hash(name),
    };
    mimoid::frontend_ir::FrontendAlt {
        tag,
        ctor_name: name.to_owned(),
        bindings: fields.iter().map(|f| (*f).to_owned()).collect(),
        body,
    }
}

fn case_of(value: E, alts: Vec<mimoid::frontend_ir::FrontendAlt>) -> E {
    case_expr(value, alts, None)
}

fn number(n: E, expected: i64) -> E {
    line(if_else(
        p2(PrimOp::Eq, n, int(expected)),
        str_lit("ok"),
        str_lit("wrong"),
    ))
}

const HOSTED: &str = r#"
module Main where

import qualified Data.ByteString as B
import qualified Data.ByteString.Lazy as L
import qualified Data.Map as M

whole, dropped, none :: B.ByteString -> B.ByteString
whole b = b
dropped b = B.drop 3 b
none b = B.drop 100 b

pair :: B.ByteString -> (Int, B.ByteString)
pair b = (B.length b, B.drop 1 b)

perhaps :: B.ByteString -> Maybe B.ByteString
perhaps b = if B.null b then Nothing else Just (B.drop 1 b)

choice :: Int -> B.ByteString -> Either B.ByteString (Maybe (B.ByteString, Int))
choice 0 b = Left (B.take 2 b)
choice _ b = Right (Just (B.drop 4 b, 7))

action :: B.ByteString -> IO B.ByteString
action b = putStr "running " >> return (B.drop 2 b)

inner :: Maybe (B.ByteString -> B.ByteString)
inner = Just (B.drop 1)

curried :: B.ByteString -> Int -> B.ByteString -> B.ByteString
curried a = \n b -> B.drop n (a <> b)

callHost :: (B.ByteString -> B.ByteString) -> Maybe B.ByteString -> Int
callHost f (Just b) = B.length (B.drop 1 (f (B.drop 1 b)))
callHost _ Nothing = 0

boomBytes :: Int -> Maybe B.ByteString
boomBytes n = Just (error ("boom " ++ show n))

boomInt :: Int -> Maybe Int
boomInt n = Just (error ("boom " ++ show n))

keep :: a -> a
keep x = x

lazyLength :: L.ByteString -> Int
lazyLength b = B.length (L.toStrict b)

parts :: B.ByteString -> [B.ByteString]
parts b = [B.drop 1 b]

data Box = Box B.ByteString Int

box :: B.ByteString -> Box
box b = Box (B.drop 1 b) 5

unbox, listed, mapped, passed :: B.ByteString -> Int
unbox b = case keep (box b) of Box x n -> B.length x + n
listed b = sum (map B.length (parts b))
mapped b = sum (map B.length (M.elems (M.fromList [(1 :: Int, B.drop 1 b), (2, b)])))
passed b = B.length (keep (B.drop 1 b))
"#;

const HOST_EXPORTS: [&str; 14] = [
    "whole",
    "dropped",
    "none",
    "pair",
    "perhaps",
    "choice",
    "action",
    "inner",
    "curried",
    "callHost",
    "boomBytes",
    "boomInt",
    "keep",
    "lazyLength",
];

fn hosted() -> FrontendCoreModule {
    let exports = HOST_EXPORTS.map(str::to_owned);
    compile_program_with_exports(&source(HOSTED), &exports)
        .expect("compile for a host")
        .remove(0)
}

#[test]
fn adr0198_i2_host_sees_plain_bytes() {
    let input = || str_lit("abcdef");
    let just = |fields: &[&str], body| alt("Prelude.Just", fields, body);
    let nothing = |body| alt("Prelude.Nothing", &[], body);
    let caught = |e| try_catch(e, "_x", line(str_lit("exception")));
    let steps = vec![
        line(app("whole", vec![input()])),
        line(app("dropped", vec![input()])),
        number(p1(PrimOp::BytesLen, app("dropped", vec![input()])), 3),
        number(p1(PrimOp::BytesLen, app("none", vec![input()])), 0),
        case_of(
            app("pair", vec![input()]),
            vec![alt(
                "_Tuple2",
                &["n", "b"],
                let_in("_n", number(var("n"), 6), line(var("b"))),
            )],
        ),
        case_of(
            app("perhaps", vec![input()]),
            vec![just(&["b"], line(var("b"))), nothing(unit())],
        ),
        case_of(
            app("perhaps", vec![str_lit("")]),
            vec![
                just(&["b"], line(var("b"))),
                nothing(line(str_lit("nothing"))),
            ],
        ),
        case_of(
            app("choice", vec![int(0), input()]),
            vec![
                alt("Prelude.Left", &["b"], line(var("b"))),
                alt("Prelude.Right", &["r"], unit()),
            ],
        ),
        case_of(
            app("choice", vec![int(1), input()]),
            vec![
                alt("Prelude.Left", &["b"], unit()),
                alt(
                    "Prelude.Right",
                    &["r"],
                    case_of(
                        var("r"),
                        vec![
                            just(
                                &["t"],
                                case_of(
                                    var("t"),
                                    vec![alt("_Tuple2", &["b", "n"], line(var("b")))],
                                ),
                            ),
                            nothing(unit()),
                        ],
                    ),
                ),
            ],
        ),
        // The action runs when the host runs it.
        let_in(
            "act",
            app("action", vec![input()]),
            let_in(
                "_s",
                line(str_lit("not yet")),
                line(call_closure(var("act"), vec![unit()])),
            ),
        ),
        case_of(
            app("inner", Vec::new()),
            vec![
                just(&["f"], line(call_closure(var("f"), vec![input()]))),
                nothing(unit()),
            ],
        ),
        line(app("curried", vec![str_lit("ab"), int(1), str_lit("cd")])),
        number(
            app(
                "callHost",
                vec![
                    closure("host_identity", Vec::new()),
                    make_con(ctor_hash("Prelude.Just"), "Prelude.Just", vec![input()]),
                ],
            ),
            4,
        ),
        caught(case_of(
            app("boomBytes", vec![int(1)]),
            vec![just(&["b"], line(str_lit("value"))), nothing(unit())],
        )),
        caught(case_of(
            app("boomInt", vec![int(1)]),
            vec![just(&["b"], line(str_lit("value"))), nothing(unit())],
        )),
        line(app("keep", vec![input()])),
    ];
    // What the host gives as a function takes and gives bytes.
    let identity = simple_fn(
        "host_identity",
        false,
        vec!["b".to_owned()],
        if_else(
            p2(PrimOp::Eq, p1(PrimOp::BytesLen, var("b")), int(5)),
            var("b"),
            str_lit(""),
        ),
    );
    same_everywhere(
        &with_host(hosted(), steps, vec![identity]),
        "abcdef\ndef\nok\nok\nok\nbcdef\nbcdef\nnothing\nab\nef\nnot yet\nrunning cdef\nbcdef\n\
         bcd\nok\nexception\nvalue\nabcdef\n",
    );
}

/// Type families, equalities and arguments with `forall` do not hide a `ByteString`.
#[test]
fn adr0198_i2_host_sees_plain_bytes_in_types_of_adr0183() {
    let text = r#"
{-# LANGUAGE TypeFamilies, RankNTypes #-}
module Main where

import qualified Data.ByteString as B

type family Raw a
type instance Raw Int = B.ByteString

family :: Raw Int -> Maybe (Raw Int)
family b = Just (B.drop 1 b)

equal :: (a ~ B.ByteString) => a -> a
equal b = B.drop 2 b

anyOf :: (forall a. a -> B.ByteString) -> Int
anyOf f = B.length (B.drop 1 (f 'x')) + B.length (f True)

shown :: (forall a. Show a => a -> B.ByteString) -> Int
shown f = B.length (B.drop 1 (f 'x'))
"#;
    let exports = ["family", "equal", "anyOf", "shown"].map(str::to_owned);
    let core = compile_program_with_exports(&source(text), &exports)
        .expect("compile for a host")
        .remove(0);
    let steps = vec![
        case_of(
            app("family", vec![str_lit("abcdef")]),
            vec![
                alt("Prelude.Just", &["b"], line(var("b"))),
                alt("Prelude.Nothing", &[], unit()),
            ],
        ),
        line(app("equal", vec![str_lit("abcdef")])),
        number(app("anyOf", vec![closure("host_any", Vec::new())]), 5),
        number(app("shown", vec![closure("host_shown", Vec::new())]), 2),
    ];
    let funcs = vec![
        simple_fn("host_any", false, vec!["x".to_owned()], str_lit("abc")),
        simple_fn(
            "host_shown",
            false,
            vec!["d".to_owned(), "x".to_owned()],
            str_lit("abc"),
        ),
    ];
    same_everywhere(&with_host(core, steps, funcs), "bcdef\ncdef\nok\nok\n");
}

/// A `newtype` is the value in it (ADR 0186), but its type is not `ByteString`: the host gets
/// the three fields, as it does for a field of a `data`, and gives them back.
#[test]
fn adr0198_i2_newtypes_are_not_converted() {
    let text = r#"
module Main where

import qualified Data.ByteString as B

newtype Name = Name B.ByteString

name :: B.ByteString -> Name
name b = Name (B.drop 1 b)

shorter :: Name -> Name
shorter (Name b) = Name (B.drop 1 b)

bytes :: Name -> B.ByteString
bytes (Name b) = b

perhaps :: B.ByteString -> Maybe Name
perhaps b = Just (Name (B.drop 2 b))

size :: Maybe Name -> Int
size (Just (Name b)) = B.length b
size Nothing = 0
"#;
    let exports = ["name", "shorter", "bytes", "perhaps", "size"].map(str::to_owned);
    let core = compile_program_with_exports(&source(text), &exports)
        .expect("compile for a host")
        .remove(0);
    let mut opts = CompileOptions::for_embedding();
    opts.target = TargetTriple::Wasm32UnknownUnknown;
    opts.emit = EmitKind::StaticLib;
    let out = compile_frontend_core(&core, &opts).expect("compile wasm");
    for (name, is_bytes) in [("name", true), ("shorter", false), ("bytes", false)] {
        let f = out.abi.exports.iter().find(|f| f.name == name).expect(name);
        assert_eq!(f.params[0] == ValType::Bytes, is_bytes, "{name}");
    }

    let input = || str_lit("abcdef");
    let fields = |value| {
        case_of(
            value,
            vec![alt(
                "Data.ByteString.Internal.BytesSlice",
                &["b", "o", "n"],
                let_in(
                    "_b",
                    line(var("b")),
                    let_in("_o", number(var("o"), 2), number(var("n"), 4)),
                ),
            )],
        )
    };
    let steps = vec![
        fields(app("shorter", vec![app("name", vec![input()])])),
        line(app("bytes", vec![app("name", vec![input()])])),
        line(app("bytes", vec![bytes_slice(input(), 2, 3)])),
        number(app("size", vec![app("perhaps", vec![input()])]), 4),
    ];
    same_everywhere(
        &with_host(core, steps, Vec::new()),
        "abcdef\nok\nok\nbcdef\ncde\nok\n",
    );
}

#[test]
fn adr0198_i2_manifest_has_bytes_where_the_wrapper_converts() {
    let mut opts = CompileOptions::for_embedding();
    opts.target = TargetTriple::Wasm32UnknownUnknown;
    opts.emit = EmitKind::StaticLib;
    let out = compile_frontend_core(&hosted(), &opts).expect("compile wasm");
    let params = |name: &str| {
        let f = out.abi.exports.iter().find(|f| f.name == name).expect(name);
        f.params.clone()
    };
    let is_bytes =
        |name: &str| -> Vec<bool> { params(name).iter().map(|p| *p == ValType::Bytes).collect() };
    assert_eq!(is_bytes("dropped"), [true]);
    assert_eq!(is_bytes("curried"), [true, false, true]);
    assert_eq!(is_bytes("callHost"), [false, false]);
    assert_eq!(is_bytes("lazyLength"), [false]);
    assert_eq!(is_bytes("keep"), [false]);
}

#[test]
fn adr0198_i3_slice_bounds() {
    let mods = compile_program(&source(&fixture("slices.hs"))).expect("compile Haskell");
    same_everywhere(&mods, &fixture("slices.txt"));
}

/// The compiler recurses on deep expressions; this gives it the stack that the CLI gives it. The
/// thread keeps the name of the test, because the harness names its directories after it.
fn on_big_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    let name = std::thread::current().name().unwrap_or("test").to_owned();
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .name(name)
            .stack_size(512 * 1024 * 1024)
            .spawn_scoped(scope, f)
            .expect("spawn")
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}

/// Checks that the program of a fixture writes what it writes with GHC.
fn as_in_ghc(name: &str) {
    on_big_stack(|| compare_with_ghc(name));
}

fn compare_with_ghc(name: &str) {
    let mods = compile_program(&source(&fixture(&format!("{name}.hs")))).expect("compile Haskell");
    same_everywhere(&mods, &fixture(&format!("{name}.txt")));
}

/// The instances are visible to a program that imports only the module of the type.
#[test]
fn adr0198_i3_instances_come_with_the_type() {
    as_in_ghc("internal_only");
}

/// The build steps of a program write into the chunks.
#[test]
fn adr0198_i10_build_steps_write_their_bytes() {
    as_in_ghc("steps");
}

#[test]
fn adr0198_i3_strict_functions() {
    as_in_ghc("bytestring");
    as_in_ghc("text");
}

#[test]
fn adr0198_i4_chunk_boundaries() {
    as_in_ghc("boundaries");
}

#[test]
fn adr0198_i5_lazy_chunks() {
    as_in_ghc("lazy_bytestring");
    as_in_ghc("lazy_text");
}

/// The hashes of what all characters become are those of GHC. A run takes long, so only the
/// native program runs.
#[test]
fn adr0198_i6_every_character() {
    assert_eq!(
        run_natively("every_character", &fixture("every_character.hs")),
        fixture("every_character.txt")
    );
}

#[test]
fn adr0198_i7_decoders() {
    as_in_ghc("encoding");
}

#[test]
fn adr0198_i8_text_is_utf8() {
    as_in_ghc("utf8");
}

#[test]
fn adr0198_i10_chunk_sizes() {
    as_in_ghc("bytestring_builder");
    as_in_ghc("text_builder");
}

/// The sections of a file, which begin with a line `=== name`.
fn sections(text: &str) -> Vec<(&str, &str)> {
    text.split("=== ")
        .skip(1)
        .map(|s| s.split_once('\n').unwrap())
        .collect()
}

/// The programs that need `read` for strings, which ADR 0197 adds to `Prelude` and which is not
/// there yet.
const NEEDS_ADR_0197: &[&str] = &["text ord and read"];

/// Runs every fourth program of the ADR. `-- exits with 1` after a program means that GHC
/// stops with an exception and writes nothing.
fn programs(quarter: usize) {
    let text = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text/programs.txt"),
    )
    .unwrap();
    for program in text.split("@@").skip(1).skip(quarter).step_by(4) {
        let (name, rest) = program.split_once('\n').unwrap();
        if NEEDS_ADR_0197.contains(&name) {
            continue;
        }
        println!("{name}");
        if let Some((program, _)) = rest.split_once("\n-- exits with 1\n") {
            let out = output_of(&name.replace(' ', "_"), program);
            assert!(!out.status.success() && out.stdout.is_empty(), "{name}");
        } else {
            let (program, expected) = rest.split_once("\n--\n").unwrap();
            same_everywhere(&compile_program(&source(program)).unwrap(), expected);
        }
    }
}

#[test]
fn adr0198_a1_programs_1() {
    on_big_stack(|| programs(0));
}

#[test]
fn adr0198_a1_programs_2() {
    on_big_stack(|| programs(1));
}

#[test]
fn adr0198_a1_programs_3() {
    on_big_stack(|| programs(2));
}

#[test]
fn adr0198_a1_programs_4() {
    on_big_stack(|| programs(3));
}

/// Every name has the type that it has in GHC. `names.txt` is made from the output of
/// `:browse`, without the names that the ADR leaves to others.
#[test]
fn adr0198_a2_names_have_the_types_of_ghc() {
    let names = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/text/names.txt"),
    )
    .unwrap();
    let mut wrong = String::new();
    for (module, body) in sections(&names) {
        let text = format!(
            "{{-# LANGUAGE RankNTypes #-}}\nmodule Main where\n{body}main :: IO ()\nmain = return ()\n"
        );
        if let Err(e) = on_big_stack(|| compile_program(&source(&text)).map(drop)) {
            wrong += &format!("{module}: {e}\n");
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}

/// Runs a program natively, which can have `foreign` declarations.
fn run_natively(name: &str, text: &str) -> String {
    let out = output_of(name, text);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

/// Builds and runs a program natively.
fn output_of(name: &str, text: &str) -> std::process::Output {
    output_with_input(name, text, "")
}

fn output_with_input(name: &str, text: &str, input: &str) -> std::process::Output {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("mimoid_adr0198_{}_{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (hs, exe) = (dir.join("Main.hs"), dir.join("main"));
    std::fs::write(&hs, text).unwrap();
    let stdin = dir.join("stdin");
    std::fs::write(&stdin, input).unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .arg(&hs)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    let out = Command::new(&exe)
        .current_dir(&dir)
        .stdin(std::fs::File::open(&stdin).unwrap())
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(dir);
    out
}

#[test]
fn adr0198_i3_addresses_of_haskell_and_of_c() {
    assert_eq!(run_natively("raw", &fixture("raw.hs")), fixture("raw.txt"));
}

/// A byte string of C memory has its own bytes. GHC would show the change.
/// A program that imports nothing from `Foreign.C` has the names that need addresses of C.
#[test]
fn adr0198_a2_names_with_addresses_of_c() {
    assert_eq!(
        run_natively("cnames", &fixture("cnames.hs")),
        fixture("cnames.txt")
    );
}

#[test]
fn adr0198_a2_handles_and_files() {
    let out = output_with_input("handles", &fixture("handles.hs"), "l\u{e9}ne\nabc");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), fixture("handles.txt"));
}

#[test]
fn adr0198_i3_c_memory_is_copied() {
    let text = r#"
module Main where
import Data.ByteString.Internal (ByteString (..))
import Data.Word (Word8)
import Foreign.C.Types (CSize (..))
import Foreign.ForeignPtr (newForeignPtr_)
import Foreign.Ptr (Ptr)
import Foreign.Storable (pokeByteOff)
foreign import ccall unsafe "stdlib.h malloc" c_malloc :: CSize -> IO (Ptr Word8)
main :: IO ()
main = do
  p <- c_malloc 2
  pokeByteOff p 0 (65 :: Word8)
  pokeByteOff p 1 (66 :: Word8)
  fp <- newForeignPtr_ p
  let b = BS fp 2
  b `seq` pokeByteOff p 0 (90 :: Word8)
  print b
"#;
    assert_eq!(run_natively("copied", text), "\"AB\"\n");
}

/// A thousand parts of a megabyte, all alive, take the memory of one.
#[test]
fn adr0198_i1_slices_share_bytes() {
    let text = r#"
module Main where
import qualified Data.ByteString as B
import qualified Data.ByteString.Char8 as C

suffixes :: B.ByteString -> [B.ByteString]
suffixes b = B.empty : [f i | i <- [1 .. 1000], f <- [\n -> B.drop n b, \n -> snd (B.splitAt n b)]]

lengths :: [B.ByteString] -> Int
lengths = sum . map B.length

walk :: B.ByteString -> Int -> Int
walk b n = if B.null b then n else walk (B.drop 1 b) (n + 1)

keepAll :: B.ByteString -> [B.ByteString]
keepAll b = let xs = suffixes b in lengths xs `seq` xs

steps :: B.ByteString -> Int
steps b = walk b 0

pieces :: B.ByteString -> Int
pieces b = length (C.split 'a' b)
"#;
    let exports = ["keepAll", "steps", "pieces"].map(str::to_owned);
    let mods = compile_program_with_exports(&source(text), &exports).expect("compile");
    let Some(target) = host_target() else {
        return;
    };
    let mut opts = CompileOptions::for_embedding();
    opts.target = target;
    opts.emit = EmitKind::StaticLib;
    let out = compile_frontend_core(&mods[0], &opts).expect("compile native");
    let c = r#"
#include <stdint.h>
#include <stdio.h>
#include <string.h>
extern void *__mimoid_alloc(int64_t size);
extern int64_t __mimoid_heap_in_use(void);
extern void __mimoid_drop(int64_t v);
extern int64_t keepAll(int64_t b), steps(int64_t b), pieces(int64_t b);
static int64_t bytes(int64_t n) {
    uint32_t *p = __mimoid_alloc(16 + ((n + 7) & ~7));
    p[0] = 1; p[1] = 0x42415252u; p[2] = (uint32_t)n; p[3] = 0;
    memset(p + 4, 'a', n);
    return (int64_t)(uintptr_t)p;
}
int main(void) {
    int64_t n = 1000000;
    int64_t before = __mimoid_heap_in_use();
    int64_t all = keepAll(bytes(n));
    int64_t used = __mimoid_heap_in_use() - before;
    printf("%s\n", used < 2 * n ? "shared" : "copied");
    __mimoid_drop(all);
    /* An immediate integer has a low bit of one. */
    printf("%lld\n", (long long)(steps(bytes(n)) >> 1));
    printf("%lld\n", (long long)(pieces(bytes(n)) >> 1));
    return 0;
}
"#;
    let dir = std::env::temp_dir().join(format!("mimoid_adr0198_{}_i1", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.a"), &out.artifact).unwrap();
    std::fs::write(dir.join("main.c"), c).unwrap();
    let cc = Command::new("cc")
        .current_dir(&dir)
        .args(["-O1", "main.c", "lib.a", "-o", "main", "-lm"])
        .output()
        .unwrap();
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    let run = Command::new(dir.join("main")).output().unwrap();
    let _ = std::fs::remove_dir_all(dir);
    assert!(run.status.success(), "{run:?}");
    assert_eq!(
        String::from_utf8_lossy(&run.stdout),
        "shared\n1000000\n1000001\n"
    );
}

/// The value that a frontend makes for a byte string.
fn bytes_slice(bytes: E, offset: i64, len: i64) -> E {
    const NAME: &str = "Data.ByteString.Internal.BytesSlice";
    make_con(ctor_hash(NAME), NAME, vec![bytes, int(offset), int(len)])
}

#[test]
fn adr0198_i9_frontend_sees_one_representation() {
    let out = compile_program_with_options(&source(HOSTED), &HaskellCompileOptions::default())
        .expect("compile for a frontend");
    let whole = out
        .core
        .funcs
        .iter()
        .find(|f| f.name == "Main__whole")
        .expect("Main__whole");
    assert_eq!(
        whole.param_types,
        [mimoid::frontend_ir::FrontendValType::Unknown]
    );

    // The bytes of a value, whose fields are evaluated.
    let show = |value: E, offset: i64, len: i64| {
        case_of(
            value,
            vec![alt(
                "Data.ByteString.Internal.BytesSlice",
                &["b", "o", "n"],
                let_in(
                    "_a",
                    number(var("o"), offset),
                    let_in("_b", number(var("n"), len), line(var("b"))),
                ),
            )],
        )
    };
    let force = |e: E| E::Force(Box::new(e));
    let input = || bytes_slice(str_lit("abcdef"), 1, 5);
    let steps = vec![
        show(app("Main__dropped", vec![input()]), 4, 2),
        case_of(
            app("Main__pair", vec![input()]),
            vec![alt("_Tuple2", &["k", "x"], show(force(var("x")), 2, 4))],
        ),
        case_of(
            app("Main__parts", vec![input()]),
            vec![alt("Cons", &["x", "xs"], show(force(var("x")), 2, 4))],
        ),
        case_of(
            app("Main__box", vec![input()]),
            vec![alt("Main.Box", &["x", "k"], show(force(var("x")), 2, 4))],
        ),
        show(
            app("Main__keep", vec![app("Main__whole", vec![input()])]),
            1,
            5,
        ),
        number(app("Main__unbox", vec![input()]), 9),
        number(app("Main__listed", vec![input()]), 4),
        number(app("Main__mapped", vec![input()]), 9),
        number(app("Main__passed", vec![input()]), 4),
    ];
    let sliced = "ok\nok\nabcdef\n".repeat(5);
    same_everywhere(
        &with_host(out.core, steps, Vec::new()),
        &format!("{sliced}{}", "ok\n".repeat(4)),
    );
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
fn adr0198_i9_only_the_library_sees_the_parts() {
    for (import, name) in [
        ("Data.ByteString.Internal (Bytes)", "Bytes"),
        (
            "Data.ByteString.Internal (ByteString (BytesSlice))",
            "ByteString(BytesSlice)",
        ),
        ("Data.ByteString.Internal (toHostBytes)", "toHostBytes"),
        ("Data.ByteString.Internal (setByte)", "setByte"),
        ("Data.Text.Array (bytesOfArray)", "bytesOfArray"),
        ("Data.Text.Encoding (stateBytes)", "stateBytes"),
        ("Data.Text.Lazy.Builder (number)", "number"),
    ] {
        let text = format!("module Main where\nimport {import}\nmain :: IO ()\nmain = return ()\n");
        let error = compile_program(&source(&text)).expect_err(import);
        assert!(
            error.contains(&format!("does not export '{name}'")),
            "{error}"
        );
    }
    let hidden = "module Main where\nimport Data.ByteString.Internal\nmain :: IO ()\n\
                  main = print (case empty of BytesSlice _ _ n -> n)\n";
    assert!(compile_program(&source(hidden)).is_err());

    let out = compile_base_library_module_with_parser_and_options(
        "Data.ByteString.Internal",
        &HaskellCompileOptions::default(),
        &peghs_cbor_parser,
    )
    .expect("compile the library module");
    assert!(
        out.interface
            .exports
            .iter()
            .all(|e| e.name != "toHostBytes")
    );
    let bytes = out
        .interface
        .data_types
        .iter()
        .find(|d| d.name == "ByteString")
        .unwrap();
    assert!(bytes.constructors.iter().all(|c| c.name != "BytesSlice"));
}
