use mimoid_idris2::lower::compile_source;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

const LIB_ALG_IDR: &str = r#"module LibAlg
import Data.Vect
import Data.SortedMap
import Data.IOArray
import Data.Buffer
import Data.IORef

export
vdot : Vect n Int -> Vect n Int -> Int
vdot [] [] = 0
vdot (x :: xs) (y :: ys) = x * y + vdot xs ys

export
vmapSum : (a -> Int) -> Vect n a -> Int
vmapSum f [] = 0
vmapSum f (x :: xs) = f x + vmapSum f xs

partial
export
tak : Int -> Int -> Int -> Int
tak x y z = if y < x then tak (tak (x - 1) y z) (tak (y - 1) z x) (tak (z - 1) x y) else z

partial
export
ack : Int -> Int -> Int
ack m n = if m == 0 then n + 1
          else if n == 0 then ack (m - 1) 1
          else ack (m - 1) (ack m (n - 1))

partial
export
treeMapSum : Int -> Int
treeMapSum n = go 0 empty
  where
    go : Int -> SortedMap Int Int -> Int
    go i m = if i >= n then foldl (+) 0 m
             else go (i + 1) (insert ((i * 7) `mod` n) (i * i + 1) m)

partial
export
mutBench : Int -> IO Int
mutBench n = do
  arr <- newArray n
  buf <- newBuffer (n * 2)
  r <- newIORef 0
  let loop : Int -> IO Int
      loop i = if i >= n then readIORef r
               else do
                 _ <- writeArray arr i (i * 3)
                 v <- readArray arr i
                 let val : Int = case v of Just x => x; Nothing => 0
                 case buf of
                   Just b => setBits8 b i (cast ((val + 5) `mod` 251))
                   Nothing => pure ()
                 bval <- case buf of
                           Just b => getBits8 b i
                           Nothing => pure (the Bits8 0)
                 modifyIORef r (+ (val + cast {to=Int} (the Bits8 bval)))
                 loop (i + 1)
  loop 0

export
newtonSqrt : Double -> Int -> Double
newtonSqrt x 0 = x / 2.0
newtonSqrt x iters = go (x / 2.0) iters
  where
    go : Double -> Int -> Double
    go g k = if k <= 0 then g else go (0.5 * (g + x / g)) (k - 1)
"#;

const OFFICIAL_MAIN_IDR: &str = r#"module Main
import Data.Vect
import LibAlg

partial
main : IO ()
main = do
  let a : Vect 4 Int = [3, 5, 7, 9]
  let b : Vect 4 Int = [2, 4, 6, 8]
  putStrLn (show (vdot a b))
  putStrLn (show (vmapSum (\x => x * x) a))
  putStrLn (show (tak 12 6 3))
  putStrLn (show (ack 3 3))
  putStrLn (show (treeMapSum 40))
  mb <- mutBench 25
  putStrLn (show mb)
  let sr = newtonSqrt 2.0 8
  putStrLn (show (cast {to=Int} (sr * 1000000.0)))
"#;

const PARSER_IDR: &str = r#"module Main
import Text.Parser
import Data.List1
import Data.String

data Expr = Lit Int | Add Expr Expr | Mul Expr Expr

partial
eval : Expr -> Int
eval (Lit n) = n
eval (Add a b) = eval a + eval b
eval (Mul a b) = eval a * eval b

data Tok = TNum Int | TPlus | TMul | TLP | TRP

lexAll : List Char -> List Tok
lexAll [] = []
lexAll ('+' :: xs) = TPlus :: lexAll xs
lexAll ('*' :: xs) = TMul :: lexAll xs
lexAll ('(' :: xs) = TLP :: lexAll xs
lexAll (')' :: xs) = TRP :: lexAll xs
lexAll (c :: xs) =
  if isSpace c then lexAll xs
  else if isDigit c then goNum (ord c - ord '0') xs
  else lexAll xs
  where
    goNum : Int -> List Char -> List Tok
    goNum acc [] = [TNum acc]
    goNum acc (d :: ds) = if isDigit d then goNum (acc * 10 + (ord d - ord '0')) ds
                          else TNum acc :: lexAll (d :: ds)

partial
pNum : Grammar () Tok True Expr
pNum = terminal "num" (\case TNum n => Just (Lit n); _ => Nothing)

mutual
  partial
  pAtom : Grammar () Tok True Expr
  pAtom = pNum <|> (do
    _ <- terminal "(" (\case TLP => Just (); _ => Nothing)
    e <- pAdd
    _ <- terminal ")" (\case TRP => Just (); _ => Nothing)
    pure e)

  partial
  pMul : Grammar () Tok True Expr
  pMul = do
    l <- pAtom
    rest <- many (do _ <- terminal "*" (\case TMul => Just (); _ => Nothing); pAtom)
    pure (foldl Mul l rest)

  partial
  pAdd : Grammar () Tok True Expr
  pAdd = do
    l <- pMul
    rest <- many (do _ <- terminal "+" (\case TPlus => Just (); _ => Nothing); pMul)
    pure (foldl Add l rest)

partial
main : IO ()
main = do
  let toks = lexAll (unpack "(2 + 3) * (4 + 5 * 6) + 100")
  case parse pAdd (map (\t => MkBounded t False (MkBounds 0 0 0 0)) toks) of
    Right (res, []) => putStrLn (show (eval res))
    _ => putStrLn "ERR"
"#;

#[test]
fn idris2_rejects_invalid_syntax() {
    let err = compile_source(Path::new("Bad.idr"), "module Bad\nfoo = = =", true)
        .expect_err("must reject invalid Idris2 syntax");
    assert!(err.contains("syntax error"), "unexpected err: {err}");
}

#[test]
fn idris2_official_multi_e2e() {
    let main_m = compile_source(Path::new("OfficialMain.idr"), OFFICIAL_MAIN_IDR, true)
        .expect("compile OfficialMain");
    let lib_m =
        compile_source(Path::new("LibAlg.idr"), LIB_ALG_IDR, false).expect("compile LibAlg");
    assert_e2e_wasm_and_native(&[main_m, lib_m], "140\n164\n4\n61\n20580\n1925\n1414213\n");
}

#[test]
fn idris2_parser_e2e() {
    let m =
        compile_source(Path::new("ParserIdr.idr"), PARSER_IDR, true).expect("compile ParserIdr");
    assert_e2e_wasm_and_native(&[m], "270\n");
}

#[test]
fn adr0024_i7_idris2_probe_bits_str_math_e2e() {
    let src = r#"module IdrExt
import Data.Bits
main : IO ()
main = do
  let b = (shiftL 3 4) .|. (xor 15 6)
  let s = cast {to=Int} (sqrt 64.0)
  let l = length "mimoid"
  putStr (show b ++ " " ++ show s ++ " ")
  printLn l
"#;
    let m = compile_source(Path::new("IdrExt.idr"), src, true).expect("compile IdrExt");
    assert_e2e_wasm_and_native(&[m], "57 8 6\n");
}

// ADR 0051: unsupported declarations are reported, not silently dropped.

fn adr0051_assert_unsupported(src: &str, line: usize, col: usize, kind: &str) {
    let err = compile_source(Path::new("Adr0051.idr"), src, true)
        .expect_err("must report an unsupported declaration");
    let want = format!("{line}:{col}: unsupported declaration `{kind}`");
    assert!(err.contains(&want), "want `{want}`, got: {err}");
}

fn adr0051_fn_names(src: &str, is_entry: bool) -> Vec<String> {
    let m = compile_source(Path::new("Adr0051.idr"), src, is_entry).expect("compile");
    m.funcs.iter().map(|f| f.name.clone()).collect()
}

fn adr0051_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0051_idris2_{}_{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

const ADR0051_A2_SRC: &str =
    "namespace N\n  f : Int -> Int\n  f x = x + 1\n\nmain : IO ()\nmain = putStrLn \"1\"\n";

#[test]
fn adr0051_i1_namespace_is_reported() {
    adr0051_assert_unsupported(ADR0051_A2_SRC, 1, 1, "NamespaceDecl");
}

#[test]
fn adr0051_i1_parameters_is_reported() {
    adr0051_assert_unsupported(
        "parameters (n : Int)\n  f : Int -> Int\n  f x = x + n\n",
        1,
        1,
        "ParamDecls",
    );
}

#[test]
fn adr0051_i1_using_is_reported() {
    adr0051_assert_unsupported(
        "using (a : Type)\n  f : a -> a\n  f x = x\n",
        1,
        1,
        "UsingDecls",
    );
}

#[test]
fn adr0051_i1_implementation_is_reported() {
    adr0051_assert_unsupported(
        "data D = A | B\n\nimplementation Show D where\n  show A = \"A\"\n  show B = \"B\"\n",
        3,
        1,
        "ImplDecl",
    );
}

#[test]
fn adr0051_i1_interface_default_is_reported() {
    adr0051_assert_unsupported(
        "interface Sz a where\n  sz : a -> Int\n  sz _ = 0\n",
        1,
        1,
        "IfaceDecl",
    );
}

#[test]
fn adr0051_i1_record_is_reported() {
    adr0051_assert_unsupported(
        "record P where\n  constructor MkP\n  x : Int\n",
        1,
        1,
        "RecordDecl",
    );
}

#[test]
fn adr0051_i1_run_elab_is_reported() {
    adr0051_assert_unsupported("%runElab foo\n", 1, 1, "RunElabDecl");
}

#[test]
fn adr0051_i1_transform_is_reported() {
    adr0051_assert_unsupported("%transform \"t\" f = g\n", 1, 1, "TransformDecl");
}

#[test]
fn adr0051_i1_unsupported_inside_mutual_is_reported() {
    adr0051_assert_unsupported(
        "mutual\n  f : Int -> Int\n  f x = x\n  namespace N\n    g : Int\n    g = 1\n",
        4,
        3,
        "NamespaceDecl",
    );
}

#[test]
fn adr0051_i1_unsupported_after_lowered_is_reported() {
    adr0051_assert_unsupported(
        "f : Int -> Int\nf x = x\n\nrecord P where\n  constructor MkP\n  x : Int\n",
        4,
        1,
        "RecordDecl",
    );
}

#[test]
fn adr0051_i2_empty_source_is_unchanged() {
    assert_eq!(adr0051_fn_names("", true), Vec::<String>::new());
    assert_eq!(adr0051_fn_names("", false), Vec::<String>::new());
}

#[test]
fn adr0051_i2_no_code_only_source_is_unchanged() {
    let src = "module M\n\nimport Data.List\n\n%default total\n\ninfixl 5 +++\n\ndata D = A | B\n\nf : Int -> Int\n\ninterface Sz a where\n  sz : a -> Int\n";
    assert_eq!(adr0051_fn_names(src, false), Vec::<String>::new());
}

#[test]
fn adr0051_i2_failing_block_is_ok() {
    let src = "module M\n\nfailing \"Mismatch\"\n  g : Int\n  g = \"a\"\n";
    assert_eq!(adr0051_fn_names(src, false), Vec::<String>::new());
}

#[test]
fn adr0051_i2_existing_e2e_sources_are_unchanged() {
    // Recorded before ADR 0051 was implemented.
    let cases: [(&str, bool, &[&str]); 3] = [
        (
            LIB_ALG_IDR,
            false,
            &[
                "vdot",
                "vmapSum",
                "tak",
                "ack",
                "_lam_43",
                "_rt_LibAlg__foldl",
                "_rt_LibAlg__sm_insert",
                "_lam_46",
                "LibAlg__go_38",
                "treeMapSum",
                "_lam_74",
                "_lam_97",
                "LibAlg__loop_51",
                "mutBench",
                "LibAlg__go_108",
                "newtonSqrt",
            ],
        ),
        (
            OFFICIAL_MAIN_IDR,
            true,
            &["_lam_5", "Main__main", "mimoid_entry"],
        ),
        (
            PARSER_IDR,
            true,
            &[
                "Main__eval",
                "Main__goNum_25",
                "Main__lexAll",
                "_lam_60",
                "_rt_Main__term_fn",
                "_rt_Main__terminal",
                "Main__pNum",
                "_lam_64",
                "_lam_75",
                "_lam_81",
                "_lam_85",
                "_rt_Main__alt_fn",
                "_rt_Main__alt",
                "Main__pAtom",
                "_lam_94",
                "_lam_100",
                "_rt_Main__rev",
                "_rt_Main__many_go",
                "_rt_Main__many_fn",
                "_rt_Main__many",
                "_lam_107",
                "_rt_Main__foldl",
                "_lam_109",
                "_lam_112",
                "Main__pMul",
                "_lam_121",
                "_lam_127",
                "_lam_134",
                "_lam_136",
                "_lam_139",
                "Main__pAdd",
                "_rt_Main__unpack",
                "_lam_142",
                "_rt_Main__map",
                "Main__main",
                "mimoid_entry",
            ],
        ),
    ];
    for (src, is_entry, want) in cases {
        assert_eq!(adr0051_fn_names(src, is_entry), want);
    }
}

#[test]
fn adr0051_i3_first_of_two_unsupported_is_reported() {
    adr0051_assert_unsupported(
        "%runElab foo\n\nnamespace N\n  g : Int\n  g = 1\n",
        1,
        1,
        "RunElabDecl",
    );
    adr0051_assert_unsupported(
        "namespace N\n  g : Int\n  g = 1\n\n%runElab foo\n",
        1,
        1,
        "NamespaceDecl",
    );
}

#[test]
fn adr0051_i4_dump_cst_exits_zero_on_unsupported() {
    let dir = adr0051_tmp_dir("i4");
    let src = dir.join("Main.idr");
    std::fs::write(&src, ADR0051_A2_SRC).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-idris2"))
        .arg(&src)
        .arg("--dump-cst")
        .output()
        .expect("run mimoid-idris2");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("=== CST") && stdout.contains("NamespaceDecl"),
        "stdout: {stdout}"
    );
}

#[test]
fn adr0051_i5_cli_exits_one_without_output() {
    let dir = adr0051_tmp_dir("i5");
    let src = dir.join("Main.idr");
    let obj = dir.join("main.o");
    std::fs::write(&src, ADR0051_A2_SRC).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-idris2"))
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .args(["--emit", "obj"])
        .output()
        .expect("run mimoid-idris2");
    assert_eq!(out.status.code(), Some(1));
    assert!(!obj.exists(), "output file must not be created");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let want = format!(
        "idris2: {}:1:1: unsupported declaration `NamespaceDecl`",
        src.display()
    );
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}
