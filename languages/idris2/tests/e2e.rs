use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::{FRONTEND, collect_interface, compile_source, parse};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::names::NameEnv;
use std::collections::BTreeSet;
use std::path::Path;

/// Compile `(file name, source)` inputs as one program; the first is the entry.
fn compile_all(inputs: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let inputs: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs)
}

fn assert_program_prints(inputs: &[(&str, &str)], expected: &str) {
    let mods = compile_all(inputs).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

/// Compile one input on its own, as an entry or not.
fn compile_one(path: &str, src: &str, is_entry: bool) -> Result<FrontendCoreModule, String> {
    let path = Path::new(path);
    let cst = parse(src)?;
    let env = NameEnv::from_interfaces(&[collect_interface(path, &cst, 0)?]);
    compile_source(path, &cst, 0, is_entry, &env)
}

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
    let err = compile_all(&[("Bad.idr", "module Bad\nfoo = = =")])
        .expect_err("must reject invalid Idris2 syntax");
    assert!(err.contains("syntax error"), "unexpected err: {err}");
}

#[test]
fn idris2_official_multi_e2e() {
    assert_program_prints(
        &[
            ("OfficialMain.idr", OFFICIAL_MAIN_IDR),
            ("LibAlg.idr", LIB_ALG_IDR),
        ],
        "140\n164\n4\n61\n20580\n1925\n1414213\n",
    );
}

#[test]
fn idris2_parser_e2e() {
    assert_program_prints(&[("ParserIdr.idr", PARSER_IDR)], "270\n");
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
    assert_program_prints(&[("IdrExt.idr", src)], "57 8 6\n");
}

// ADR 0051: unsupported declarations are reported, not silently dropped.

fn adr0051_assert_unsupported(src: &str, line: usize, col: usize, kind: &str) {
    let err =
        compile_one("Adr0051.idr", src, true).expect_err("must report an unsupported declaration");
    let want = format!("{line}:{col}: unsupported declaration `{kind}`");
    assert!(err.contains(&want), "want `{want}`, got: {err}");
}

fn adr0051_fn_names(src: &str, is_entry: bool) -> Vec<String> {
    let m = compile_one("Adr0051.idr", src, is_entry).expect("compile");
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

// ADR 0116 lowers `DataDecl` and `ImplDecl` inside `parameters` blocks; `%runElab` stays unsupported.
const ADR0051_A2_SRC: &str =
    "parameters (n : Int)\n  %runElab foo\n\nmain : IO ()\nmain = putStrLn \"1\"\n";

#[test]
fn adr0051_i1_unsupported_inside_namespace_is_reported() {
    adr0051_assert_unsupported("namespace N\n  %runElab foo\n", 2, 3, "RunElabDecl");
}

#[test]
fn adr0051_i1_parameters_is_reported() {
    adr0051_assert_unsupported(
        "parameters (n : Int)\n  %runElab foo\n",
        2,
        3,
        "RunElabDecl",
    );
}

#[test]
fn adr0051_i1_using_is_reported() {
    adr0051_assert_unsupported("using (a : Type)\n  %runElab foo\n", 2, 3, "RunElabDecl");
}

#[test]
fn adr0108_i1_implementation_using_is_lowered() {
    let src = "data D = A | B\n\nimplementation Show D using foo where\n  show A = \"A\"\n  show B = \"B\"\n";
    compile_one("Main.idr", src, false).expect("ImplDecl with using clause should lower");
}

#[test]
fn adr0051_i1_interface_default_is_reported() {
    adr0051_assert_unsupported(
        "parameters (n : Int)\n  interface Sz a b | a where\n    sz : a -> b -> Int\n    sz _ _ = n\n",
        2,
        3,
        "IfaceDecl",
    );
}

#[test]
fn adr0051_i1_record_is_reported() {
    adr0051_assert_unsupported("_ = 1\n", 1, 1, "Definition");
}

#[test]
fn adr0051_i1_run_elab_is_reported() {
    adr0051_assert_unsupported("%runElab foo\n", 1, 1, "RunElabDecl");
}

#[test]
fn adr0051_i1_transform_is_reported() {
    adr0051_assert_unsupported("%runElab derive \"Unknown\" [Eq]\n", 1, 1, "RunElabDecl");
}

#[test]
fn adr0051_i1_unsupported_inside_mutual_is_reported() {
    adr0051_assert_unsupported(
        "mutual\n  f : Int -> Int\n  f x = x\n  parameters (n : Int)\n    %runElab foo\n",
        5,
        5,
        "RunElabDecl",
    );
}

#[test]
fn adr0051_i1_unsupported_after_lowered_is_reported() {
    adr0051_assert_unsupported(
        "f : Int -> Int\nf x = x\n\n%runElab foo\n",
        4,
        1,
        "RunElabDecl",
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
    // Recorded before ADR 0051 was implemented. ADR 0052 qualifies every top-level function
    // with the module path and the names the lowering generates with the module path and the
    // input index (`LibAlg__1f0_`); the functions and their order are unchanged. The entry
    // sources are compiled with the files they import.
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], bool, &'a [&'a str]);
    let cases: [Case; 3] = [
        (
            LIB_ALG_IDR,
            &[],
            false,
            &[
                "LibAlg__vdot",
                "LibAlg__vmapSum",
                "LibAlg__tak",
                "LibAlg__ack",
                "LibAlg__1f0__lam_49",
                "LibAlg__1f0__rt_foldl",
                "LibAlg__1f0__rt_sm_insert",
                "LibAlg__1f0_go_38",
                "LibAlg__treeMapSum",
                "LibAlg__1f0__lam_119",
                "LibAlg__1f0_loop_57",
                "LibAlg__mutBench",
                "LibAlg__1f0_go_130",
                "LibAlg__newtonSqrt",
            ],
        ),
        (
            OFFICIAL_MAIN_IDR,
            &[("LibAlg.idr", LIB_ALG_IDR)],
            true,
            &[
                "Main__1f0__lam_5",
                "Main__1f0__rt_double_digits",
                "Main__1f0__rt_double_digits__scale",
                "Main__1f0__rt_double_digits__digits",
                "Main__1f0__rt_zeros",
                "Main__1f0__rt_show_double",
                "Main__1f0__rt_double_to_integer",
                "Main__main",
                "mimoid_entry",
            ],
        ),
        (
            PARSER_IDR,
            &[],
            true,
            &[
                "Main__eval",
                "Main__1f0_goNum_25",
                "Main__lexAll",
                "Main__1f0__lam_60",
                "Main__1f0__rt_term_fn",
                "Main__1f0__rt_terminal",
                "Main__pNum",
                "Main__1f0__lam_64",
                "Main__1f0__lam_75",
                "Main__1f0__lam_81",
                "Main__1f0__lam_85",
                "Main__1f0__rt_alt_fn",
                "Main__1f0__rt_alt",
                "Main__pAtom",
                "Main__1f0__lam_94",
                "Main__1f0__lam_100",
                "Main__1f0__rt_rev",
                "Main__1f0__rt_many_go",
                "Main__1f0__rt_many_fn",
                "Main__1f0__rt_many",
                "Main__1f0__lam_107",
                "Main__1f0__rt_foldl",
                "Main__1f0__lam_109",
                "Main__1f0__lam_112",
                "Main__pMul",
                "Main__1f0__lam_121",
                "Main__1f0__lam_127",
                "Main__1f0__lam_134",
                "Main__1f0__lam_136",
                "Main__1f0__lam_139",
                "Main__pAdd",
                "Main__1f0__rt_unpack",
                "Main__1f0__lam_144",
                "Main__1f0__rt_map",
                "Main__main",
                "mimoid_entry",
            ],
        ),
    ];
    for (src, deps, is_entry, want) in cases {
        let names = if deps.is_empty() {
            adr0051_fn_names(src, is_entry)
        } else {
            let mut inputs = vec![("Adr0051.idr", src)];
            inputs.extend_from_slice(deps);
            let mods = compile_all(&inputs).expect("compile");
            mods[0].funcs.iter().map(|f| f.name.clone()).collect()
        };
        assert_eq!(names, want);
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
        "parameters (n : Int)\n  %runElab foo\n\n%runElab bar\n",
        2,
        3,
        "RunElabDecl",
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
        stdout.contains("=== CST") && stdout.contains("ParamDecls"),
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
        "idris2: {}:2:3: unsupported declaration `RunElabDecl`",
        src.display()
    );
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}

// ADR 0052: module-qualified symbols and `import` resolution.

const ADR0052_UTIL: &str = "module Util\n\nexport\nf : Int -> Int\nf x = x + 1\n";

fn adr0052_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0052_idris2_{}_{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn adr0052_assert_error(inputs: &[(&str, &str)], want: &str) {
    let err = compile_all(inputs).expect_err("must be rejected");
    assert!(err.contains(want), "want `{want}`, got: {err}");
}

fn adr0052_main(body: &str) -> String {
    format!("module Main\n{body}")
}

#[test]
fn adr0052_i1_same_named_functions_and_lambdas_in_two_modules_link() {
    let main = adr0052_main(
        "import A\nimport B\nmain : IO ()\nmain = do\n  printLn (A.f 1)\n  printLn (B.f 10)\n",
    );
    assert_program_prints(
        &[
            ("Main.idr", &main),
            (
                "A.idr",
                "module A\nexport\nf : Int -> Int\nf x = (\\y => y + 1) x\n",
            ),
            (
                "B.idr",
                "module B\nexport\nf : Int -> Int\nf x = (\\y => y * 2) x\n",
            ),
        ],
        "2\n20\n",
    );
}

#[test]
fn adr0052_i1_symbols_are_qualified_by_module_and_input_index() {
    let main = adr0052_main("import A\nmain : IO ()\nmain = printLn (f 1)\n");
    let mods = compile_all(&[
        ("Main.idr", &main),
        (
            "A.idr",
            "module A\nexport\nf : Int -> Int\nf x = (\\y => y + 1) x\n",
        ),
    ])
    .expect("compile");
    let names: Vec<&str> = mods
        .iter()
        .flat_map(|m| m.funcs.iter())
        .map(|f| f.name.as_str())
        .collect();
    assert!(names.contains(&"A__f"), "{names:?}");
    assert!(!names.contains(&"f"), "{names:?}");
    assert!(names.contains(&"Main__main"), "{names:?}");
    assert!(
        names.iter().any(|n| n.starts_with("A__1f1__lam_")),
        "{names:?}"
    );
    assert!(names.iter().all(|n| !n.starts_with("_lam")), "{names:?}");
}

#[test]
fn adr0052_i1_module_path_falls_back_to_file_stem() {
    let mods = compile_all(&[
        (
            "Main.idr",
            "import Helper\nmain : IO ()\nmain = printLn (g 1)\n",
        ),
        ("Helper.idr", "export\ng : Int -> Int\ng x = x + 1\n"),
    ])
    .expect("compile");
    let names: Vec<&str> = mods
        .iter()
        .flat_map(|m| m.funcs.iter())
        .map(|f| f.name.as_str())
        .collect();
    assert!(names.contains(&"Helper__g"), "{names:?}");
    assert!(names.contains(&"Main__main"), "{names:?}");
}

#[test]
fn adr0052_i1_runtime_helpers_of_two_files_do_not_clash() {
    let lib = |m: &str| {
        format!(
            "module {m}\nexport\nsz : String -> Int\nsz s = foldl (\\acc, c => acc + ord c) 0 (unpack s)\n"
        )
    };
    let a = lib("A");
    let b = lib("B");
    let main = adr0052_main(
        "import A\nimport B\nmain : IO ()\nmain = do\n  printLn (A.sz \"a\")\n  printLn (B.sz \"bb\")\n",
    );
    let mods = compile_all(&[("Main.idr", &main), ("A.idr", &a), ("B.idr", &b)]).expect("compile");
    let names: Vec<&str> = mods
        .iter()
        .flat_map(|m| m.funcs.iter())
        .map(|f| f.name.as_str())
        .collect();
    assert!(names.contains(&"A__1f1__rt_unpack"), "{names:?}");
    assert!(names.contains(&"B__1f2__rt_unpack"), "{names:?}");
    assert_program_prints(
        &[("Main.idr", &main), ("A.idr", &a), ("B.idr", &b)],
        "97\n196\n",
    );
}

const ADR0052_CTOR_A: &str = "module A\npublic export\ndata TA = T Int\nexport\nget : TA -> Int\nget (T x) = x\nexport\nmake : Int -> TA\nmake x = T x\n";
const ADR0052_CTOR_B: &str = "module B\npublic export\ndata TB = T Int Int\nexport\nget : TB -> Int\nget (T x y) = x + y\nexport\nmake : Int -> Int -> TB\nmake x y = T x y\n";

#[test]
fn adr0052_i2_same_named_constructors_with_different_arity_are_distinguished() {
    let main = adr0052_main(
        "import A\nimport B\nmain : IO ()\nmain = do\n  printLn (A.get (A.make 1) + B.get (B.make 2 3))\n  printLn (case A.T 5 of A.T x => x)\n  printLn (case B.T 1 2 of B.T x y => x * 10 + y)\n",
    );
    assert_program_prints(
        &[
            ("Main.idr", &main),
            ("A.idr", ADR0052_CTOR_A),
            ("B.idr", ADR0052_CTOR_B),
        ],
        "6\n5\n12\n",
    );
}

#[test]
fn adr0052_i2_constructor_tags_are_qualified_and_builtins_fixed() {
    let main = adr0052_main(
        "import A\nmain : IO ()\nmain = printLn (case Just (A.get (A.make 1)) of Just v => v; Nothing => 0)\n",
    );
    let mods = compile_all(&[
        ("Main.idr", &main),
        ("A.idr", ADR0052_CTOR_A),
        ("B.idr", ADR0052_CTOR_B),
    ])
    .expect("compile");
    let ctor = |m: &FrontendCoreModule, name: &str| {
        m.ctors
            .iter()
            .find(|c| c.name == name)
            .map(|c| (c.tag, c.arity))
    };
    let a = ctor(&mods[1], "A__T").expect("A__T");
    let b = ctor(&mods[2], "B__T").expect("B__T");
    assert_eq!(a.1, 1);
    assert_eq!(b.1, 2);
    assert_ne!(a.0, b.0);
    for m in &mods {
        assert!(ctor(m, "T").is_none());
        assert_eq!(ctor(m, "Nil"), Some((100, 0)));
        assert_eq!(ctor(m, "Cons"), Some((101, 2)));
        assert_eq!(ctor(m, "Nothing"), Some((102, 0)));
        assert_eq!(ctor(m, "Just"), Some((103, 1)));
        assert_eq!(ctor(m, "Left"), Some((107, 1)));
        assert_eq!(ctor(m, "Right"), Some((108, 1)));
    }
}

#[test]
fn adr0052_i3_unresolved_function_reports_line_and_column() {
    adr0052_assert_error(
        &[(
            "Main.idr",
            "module Main\nmain : IO ()\nmain = printLn (g 1)\n",
        )],
        "Main.idr:3:17: unresolved name `g`",
    );
    adr0052_assert_error(
        &[("Main.idr", "module Main\nmain : IO ()\nmain = printLn y\n")],
        "Main.idr:3:16: unresolved name `y`",
    );
}

#[test]
fn adr0052_i3_reference_to_another_file_alone_is_unresolved() {
    adr0052_assert_error(
        &[(
            "Main.idr",
            "module Main\nimport Util\nmain : IO ()\nmain = printLn (f 41)\n",
        )],
        "Main.idr:2:1: unknown module `Util`",
    );
    adr0052_assert_error(
        &[(
            "Main.idr",
            "module Main\nmain : IO ()\nmain = printLn (Util.f 41)\n",
        )],
        "Main.idr:3:17: unresolved name `Util.f`",
    );
    adr0052_assert_error(
        &[(
            "Main.idr",
            "module Main\nmain : IO ()\nmain = printLn (f 41)\n",
        )],
        "Main.idr:3:17: unresolved name `f`",
    );
}

#[test]
fn adr0052_i3_unresolved_qualified_name_is_reported() {
    adr0052_assert_error(
        &[
            (
                "Main.idr",
                "module Main\nimport Util\nmain : IO ()\nmain = printLn (Util.g 41)\n",
            ),
            ("Util.idr", ADR0052_UTIL),
        ],
        "Main.idr:4:17: unresolved name `Util.g`",
    );
}

#[test]
fn adr0052_i3_unresolved_constructor_is_reported() {
    adr0052_assert_error(
        &[(
            "Main.idr",
            "module Main\nmain : IO ()\nmain = printLn (case Foo 1 of _ => 1)\n",
        )],
        "Main.idr:3:22: unresolved name `Foo`",
    );
    adr0052_assert_error(
        &[(
            "Main.idr",
            "module Main\nmain : IO ()\nmain = printLn (case 1 of Foo => 1; _ => 0)\n",
        )],
        "Main.idr:3:27: unresolved name `Foo`",
    );
}

#[test]
fn adr0052_i3_unresolved_name_inside_case_arm_is_reported() {
    adr0052_assert_error(
        &[(
            "Main.idr",
            "module Main\nmain : IO ()\nmain = printLn (case 1 of _ => g 1)\n",
        )],
        "Main.idr:3:32: unresolved name `g`",
    );
}

#[test]
fn adr0052_i3_cli_reports_unresolved_name_with_file() {
    let dir = adr0052_tmp_dir("i3_cli");
    let src = dir.join("Main.idr");
    let exe = dir.join("m");
    std::fs::write(&src, "module Main\nmain : IO ()\nmain = printLn (g 1)\n")
        .expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-idris2"))
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run mimoid-idris2");
    assert_eq!(out.status.code(), Some(1));
    assert!(!exe.exists(), "output file must not be created");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let want = format!("idris2: {}:3:17: unresolved name `g`", src.display());
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}

#[test]
fn adr0052_i3_unknown_module_is_reported_and_stdlib_is_skipped() {
    adr0052_assert_error(
        &[(
            "Main.idr",
            "module Main\nimport Data.List\nimport Nope\nmain : IO ()\nmain = printLn 1\n",
        )],
        "Main.idr:3:1: unknown module `Nope`",
    );
    adr0052_assert_error(
        &[(
            "Main.idr",
            "module Main\nimport public Nope.X\nmain : IO ()\nmain = printLn 1\n",
        )],
        "Main.idr:2:1: unknown module `Nope.X`",
    );
    adr0052_assert_error(
        &[(
            "Main.idr",
            "module Main\nimport Nope as N\nmain : IO ()\nmain = printLn 1\n",
        )],
        "Main.idr:2:1: unknown module `Nope`",
    );
    assert_program_prints(
        &[(
            "Main.idr",
            "module Main\nimport Prelude\nimport Builtin\nimport PrimIO\nimport Data.List\nimport public Control.Monad.State\nimport System.File as F\nimport Decidable.Equality\nimport Language.Reflection\nimport Text.Parser\nimport Debug.Trace\nimport Deriving.Functor\nimport Syntax.WithProof\nimport Network.Socket\nmain : IO ()\nmain = printLn 1\n",
        )],
        "1\n",
    );
}

#[test]
fn adr0052_i3_unknown_module_among_inputs_takes_precedence_over_stdlib() {
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport Data.Mine\nmain : IO ()\nmain = printLn (mine 41)\n",
            ),
            (
                "Mine.idr",
                "module Data.Mine\nexport\nmine : Int -> Int\nmine x = x + 1\n",
            ),
        ],
        "42\n",
    );
}

fn adr0052_permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    (0..items.len())
        .flat_map(|i| {
            let mut rest = items.to_vec();
            let head = rest.remove(i);
            adr0052_permutations(&rest).into_iter().map(move |mut p| {
                p.insert(0, head.clone());
                p
            })
        })
        .collect()
}

#[test]
fn adr0052_i4_permuting_non_entry_inputs_keeps_the_output() {
    let main = adr0052_main("import C\nmain : IO ()\nmain = printLn (h 5)\n");
    let deps = [
        (
            "A.idr",
            "module A\nexport\nf : Int -> Int\nf x = (\\y => y + 1) x\n",
        ),
        (
            "B.idr",
            "module B\nimport A\nexport\ng : Int -> Int\ng x = (\\y => A.f y * 2) x\n",
        ),
        (
            "C.idr",
            "module C\nimport A\nimport B\nexport\nh : Int -> Int\nh x = (\\y => g y + f 0) x\n",
        ),
    ];
    let perms = adr0052_permutations(&deps);
    assert_eq!(perms.len(), 6);
    for perm in perms {
        let mut inputs = vec![("Main.idr", main.as_str())];
        inputs.extend(perm);
        assert_program_prints(&inputs, "13\n");
    }
}

#[test]
fn adr0052_i5_a2_import_reference_prints_42() {
    // ADR 0052 A2: `import Util` and then `f 41`.
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport Util\nmain : IO ()\nmain = printLn (f 41)\n",
            ),
            ("Util.idr", ADR0052_UTIL),
        ],
        "42\n",
    );
}

#[test]
fn adr0052_i5_qualified_and_alias_references_resolve() {
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport Util\nimport Other as O\nmain : IO ()\nmain = do\n  printLn (Util.f 41)\n  printLn (O.g 1)\n  printLn (g 2)\n",
            ),
            ("Util.idr", ADR0052_UTIL),
            (
                "Other.idr",
                "module Other\nexport\ng : Int -> Int\ng x = x * 10\n",
            ),
        ],
        "42\n10\n20\n",
    );
}

#[test]
fn adr0052_i5_import_brings_constructors_and_values() {
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport A\nmain : IO ()\nmain = printLn (get (T 7) + (case make 1 of T x => x))\n",
            ),
            ("A.idr", ADR0052_CTOR_A),
        ],
        "8\n",
    );
}

#[test]
fn adr0052_i5_local_definition_shadows_import() {
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport Util\nmain : IO ()\nmain = printLn (f 2)\n  where\n    f : Int -> Int\n    f x = x * 100\n",
            ),
            ("Util.idr", ADR0052_UTIL),
        ],
        "200\n",
    );
}

#[test]
fn adr0052_i5_same_module_definition_shadows_import() {
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport Util\nf : Int -> Int\nf x = x * 10\nmain : IO ()\nmain = printLn (f 2)\n",
            ),
            ("Util.idr", ADR0052_UTIL),
        ],
        "20\n",
    );
}

#[test]
fn adr0052_i5_imported_name_shadows_builtin() {
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport Sh\nmain : IO ()\nmain = putStrLn (show 1)\n",
            ),
            (
                "Sh.idr",
                "module Sh\nexport\nshow : Int -> String\nshow x = \"sh\"\n",
            ),
        ],
        "sh\n",
    );
}

#[test]
fn adr0052_i5_import_public_reexports_one_level() {
    let mid = ("Mid.idr", "module Mid\nimport public Util\n");
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport Mid\nmain : IO ()\nmain = do\n  printLn (f 41)\n  printLn (Util.f 1)\n",
            ),
            mid,
            ("Util.idr", ADR0052_UTIL),
        ],
        "42\n2\n",
    );
    adr0052_assert_error(
        &[
            (
                "Main.idr",
                "module Main\nimport Top\nmain : IO ()\nmain = printLn (f 41)\n",
            ),
            ("Top.idr", "module Top\nimport public Mid\n"),
            mid,
            ("Util.idr", ADR0052_UTIL),
        ],
        "Main.idr:4:17: unresolved name `f`",
    );
}

#[test]
fn adr0052_i6_two_imports_of_the_same_used_name_are_an_error() {
    let a = ("A.idr", "module A\nexport\nf : Int -> Int\nf x = x + 1\n");
    let b = ("B.idr", "module B\nexport\nf : Int -> Int\nf x = x + 2\n");
    adr0052_assert_error(
        &[
            (
                "Main.idr",
                "module Main\nimport A\nimport B\nmain : IO ()\nmain = printLn (f 40)\n",
            ),
            a,
            b,
        ],
        "Main.idr:5:17: ambiguous name `f`",
    );
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport A\nimport B\nmain : IO ()\nmain = do\n  printLn (A.f 40)\n  printLn (B.f 40)\n",
            ),
            a,
            b,
        ],
        "41\n42\n",
    );
}

#[test]
fn adr0052_i6_same_definition_through_two_imports_is_not_ambiguous() {
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport Util\nimport Mid\nmain : IO ()\nmain = printLn (f 41)\n",
            ),
            ("Mid.idr", "module Mid\nimport public Util\n"),
            ("Util.idr", ADR0052_UTIL),
        ],
        "42\n",
    );
}

const ADR0052_PRIVATE: &str = "module Util\n\ng : Int -> Int\ng x = x\n\nprivate\nh : Int -> Int\nh x = x\n\nexport\nf : Int -> Int\nf x = g x + 1\n\nexport\ndata Hidden = MkHidden Int\n";

#[test]
fn adr0052_i7_non_exported_names_are_not_visible() {
    for (call, col) in [
        ("g 1", 17),
        ("h 1", 17),
        ("Util.g 1", 17),
        ("MkHidden 1", 17),
    ] {
        let main = format!("module Main\nimport Util\nmain : IO ()\nmain = printLn ({call})\n");
        let name = call.split(' ').next().unwrap();
        adr0052_assert_error(
            &[("Main.idr", &main), ("Util.idr", ADR0052_PRIVATE)],
            &format!("Main.idr:4:{col}: unresolved name `{name}`"),
        );
    }
}

#[test]
fn adr0052_i7_private_names_are_visible_in_their_own_module() {
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport Util\nmain : IO ()\nmain = printLn (f 41)\n",
            ),
            ("Util.idr", ADR0052_PRIVATE),
        ],
        "42\n",
    );
}

// ADR 0056: `namespace` blocks are lowered as nested modules.

fn adr0056_fn_names(inputs: &[(&str, &str)]) -> Vec<String> {
    compile_all(inputs)
        .expect("compile program")
        .iter()
        .flat_map(|m| m.funcs.iter().map(|f| f.name.clone()))
        .collect()
}

const ADR0056_I1_MAIN: &str = "module Main\n\nnamespace N\n  public export\n  data T = K Int\n\n  export\n  f : Int -> Int\n  f x = x + 1\n\n  namespace Deep\n    export\n    g : Int -> Int\n    g x = x * 2\n\nunK : T -> Int\nunK (K n) = n\n\nmain : IO ()\nmain = do\n  printLn (f 41)\n  printLn (N.f 41)\n  printLn (Main.N.f 41)\n  printLn (unK (N.K 3))\n  printLn (N.Deep.g 21)\n  printLn (g 21)\n";

#[test]
fn adr0056_i1_namespace_definitions_are_qualified_and_usable_unqualified() {
    let main = ("Main.idr", ADR0056_I1_MAIN);
    assert_program_prints(&[main], "42\n42\n42\n3\n42\n42\n");
    let names = adr0056_fn_names(&[main]);
    assert!(names.iter().any(|n| n == "Main__N__f"), "{names:?}");
    assert!(names.iter().any(|n| n == "Main__N__Deep__g"), "{names:?}");
    assert!(!names.iter().any(|n| n == "Main__f"), "{names:?}");
    assert!(!names.iter().any(|n| n == "Main__g"), "{names:?}");
}

const ADR0056_LIB: &str = "module Lib\n\nnamespace N\n  h : Int -> Int\n  h x = x\n\n  export\n  f : Int -> Int\n  f x = h x + 1\n\n  namespace Deep\n    public export\n    data T = K Int\n";

#[test]
fn adr0056_i1_other_files_reach_namespaces_through_the_module() {
    assert_program_prints(
        &[
            (
                "Main.idr",
                "module Main\nimport Lib\nimport Lib as L\n\nunK : Lib.N.Deep.T -> Int\nunK (Lib.N.Deep.K n) = n\n\nmain : IO ()\nmain = do\n  printLn (Lib.N.f 41)\n  printLn (L.N.f 41)\n  printLn (unK (Lib.N.Deep.K 7))\n",
            ),
            ("Lib.idr", ADR0056_LIB),
        ],
        "42\n42\n7\n",
    );
    // A name without `export` stays private to its file (ADR 0052 `I7`).
    adr0052_assert_error(
        &[
            (
                "Main.idr",
                "module Main\nimport Lib\nmain : IO ()\nmain = printLn (Lib.N.h 1)\n",
            ),
            ("Lib.idr", ADR0056_LIB),
        ],
        "Main.idr:4:17: unresolved name `Lib.N.h`",
    );
}

const ADR0056_TWO_NS: &str = "module Main\n\nnamespace A\n  export\n  f : Int -> Int\n  f x = x + 1\n\nnamespace B\n  export\n  f : Int -> Int\n  f x = x + 2\n\n";

#[test]
fn adr0056_i2_same_name_in_two_namespaces_used_unqualified_is_ambiguous() {
    let main = format!("{ADR0056_TWO_NS}main : IO ()\nmain = printLn (f 40)\n");
    adr0052_assert_error(&[("Main.idr", &main)], "Main.idr:14:17: ambiguous name `f`");
    let main = format!(
        "{ADR0056_TWO_NS}namespace C\n  export\n  g : Int -> Int\n  g x = A.f x + B.f x\n\nmain : IO ()\nmain = do\n  printLn (A.f 40)\n  printLn (B.f 40)\n  printLn (g 0)\n"
    );
    assert_program_prints(&[("Main.idr", &main)], "41\n42\n3\n");
}

#[test]
fn adr0056_i2_inner_definition_shadows_outer() {
    let main = "module Main\n\nf : Int -> Int\nf x = x + 100\n\nk : Int -> Int\nk x = x * 10\n\nnamespace N\n  export\n  f : Int -> Int\n  f x = x + 1\n\n  export\n  g : Int -> Int\n  g x = f x\n\n  export\n  h : Int -> Int\n  h x = k x\n\nnamespace M\n  export\n  u : Int -> Int\n  u x = h x + 2\n\nmain : IO ()\nmain = do\n  printLn (N.g 41)\n  printLn (N.h 4)\n  printLn (f 0)\n  printLn (M.u 4)\n";
    assert_program_prints(&[("Main.idr", main)], "42\n40\n100\n42\n");
}

#[test]
fn adr0056_i3_qualified_reference_finds_the_innermost_namespace() {
    let main = "module Main\nimport B\n\nnamespace B\n  export\n  f : Int -> Int\n  f x = x + 100\n\nnamespace A\n  namespace B\n    export\n    f : Int -> Int\n    f x = x\n\n  export\n  g : Int -> Int\n  g x = B.f x\n\nmain : IO ()\nmain = do\n  printLn (A.g 42)\n  printLn (B.f 1)\n";
    assert_program_prints(
        &[
            ("Main.idr", main),
            (
                "B.idr",
                "module B\nexport\nf : Int -> Int\nf x = x + 1000\n",
            ),
        ],
        "42\n101\n",
    );
}

#[test]
fn adr0056_i1_unsupported_declaration_inside_namespace_is_reported() {
    adr0051_assert_unsupported("namespace N\n  %runElab foo\n", 2, 3, "RunElabDecl");
}

#[test]
fn adr0056_i7_permuting_non_entry_inputs_keeps_the_output() {
    let main = adr0052_main("import C\nmain : IO ()\nmain = printLn (C.D.h 5)\n");
    let deps = [
        (
            "A.idr",
            "module A\nnamespace In\n  export\n  f : Int -> Int\n  f x = x + 1\n",
        ),
        (
            "B.idr",
            "module B\nimport A\nnamespace G\n  export\n  g : Int -> Int\n  g x = A.In.f x * 2\n",
        ),
        (
            "C.idr",
            "module C\nimport B\nnamespace D\n  export\n  h : Int -> Int\n  h x = B.G.g x + 1\n",
        ),
    ];
    let perms = adr0052_permutations(&deps);
    assert_eq!(perms.len(), 6);
    for perm in perms {
        let mut inputs = vec![("Main.idr", main.as_str())];
        inputs.extend(perm);
        assert_program_prints(&inputs, "13\n");
    }
}

#[test]
fn adr0053_a2_int_list_and_map() {
    assert_program_prints(
        &[(
            "Main.idr",
            r#"module Main

assocFind : String -> List (String, Int) -> Maybe Int
assocFind _ [] = Nothing
assocFind k ((k0, v) :: rest) = if k == k0 then Just v else assocFind k rest

main : IO ()
main = do
  let a : Int = 9223372036854775807
  let b : Int = -9223372036854775807
  let c : Int = 34359738376
  let xs : List Int = [a, b, c]
  let m : List (String, Int) = [("a", a), ("b", b), ("c", c)]
  case xs of
    [x0, x1, x2] =>
      case (assocFind "a" m, assocFind "b" m, assocFind "c" m) of
        (Just va, Just vb, Just vc) =>
          putStrLn (show x0 ++ " " ++ show x1 ++ " " ++ show x2 ++ " " ++ show va ++ " " ++ show vb ++ " " ++ show vc)
        _ => putStrLn "bad"
    _ => putStrLn "bad"
"#,
        )],
        "9223372036854775807 -9223372036854775807 34359738376 9223372036854775807 -9223372036854775807 34359738376\n",
    );
}

// ADR 0116: Idris 2 stdlib 100% compilation & ApplyClosure/DropReuse ownership.

#[test]
fn adr0116_i1_closure_apply_and_drop_reuse_no_double_free() {
    let src = r#"module Main

data Tok = TNum Int | TLP | TRP

data Ast = Lit Int | Add Ast Ast

runPred : (Tok -> Maybe Ast) -> List Tok -> Maybe (Ast, List Tok)
runPred _ [] = Nothing
runPred f (t :: ts) = case f t of
  Just a => Just (a, ts)
  Nothing => Nothing

pNum : List Tok -> Maybe (Ast, List Tok)
pNum = runPred (\case TNum n => Just (Lit n); _ => Nothing)

pOther : List Tok -> Maybe (Ast, List Tok)
pOther (TLP :: TNum n :: TRP :: ts) = Just (Lit (n + 10), ts)
pOther _ = Nothing

alt : (List Tok -> Maybe (Ast, List Tok)) -> (List Tok -> Maybe (Ast, List Tok)) -> List Tok -> Maybe (Ast, List Tok)
alt p1 p2 ts = case p1 ts of
  Just r => Just r
  Nothing => p2 ts

main : IO ()
main = case alt pNum pOther [TLP, TNum 5, TRP] of
  Just (Lit v, _) => printLn v
  _ => putStrLn "ERR"
"#;
    assert_program_prints(&[("Main.idr", src)], "15\n");
}

#[test]
fn adr0116_i2_data_and_impl_inside_using_and_parameters() {
    let src = r#"module Main

using (k : Nat)
  public export
  data FinLTE : Nat -> Nat -> Type where
    LTEZero : FinLTE Z n
    LTESucc : FinLTE m n -> FinLTE (S m) (S n)

parameters (n : Nat)
  public export
  data Boxed = MkBoxed Nat

namespace Inner
  public export
  implementation {0 p : a -> Type} -> Show (Boxed) where
    show (MkBoxed k) = show k
"#;
    compile_one("Main.idr", src, false).expect("DataDecl and ImplDecl inside using/parameters");
}

#[test]
fn adr0116_i3_builtin_deceq_has_deceq_method() {
    let src = r#"module Main

export
implementation DecEq () where
  decEq () () = Yes Refl
"#;
    compile_one("Main.idr", src, false).expect("DecEq should have decEq method");
}

#[test]
fn adr0116_i4_let_pattern_and_implicit_binder_in_scope() {
    let src = r#"module Main

data MyIORes a = MkMyIORes a Int

step : Int -> MyIORes Int
step w = MkMyIORes (w + 1) (w + 2)

runStep : Int -> Int
runStep w =
  let MkMyIORes x' w' = step w
   in x' + w'
"#;
    compile_one("Main.idr", src, false).expect("let pattern in scope");

    // An implicit binder read at run time is kept as a parameter (ADR 0336);
    // calling it when its value cannot be determined fails at the call site.
    let src = r#"module Main

addImplicit : {m : Nat} -> Fin (m + n) -> Nat
addImplicit _ = m

main : IO ()
main = printLn (addImplicit FZ)
"#;
    let error =
        compile_one("Main.idr", src, false).expect_err("undetermined implicit at call site");
    assert!(
        error.contains("cannot determine the value of `m`"),
        "{error}"
    );
}

#[test]
fn adr0116_i5_gadt_index_refinement_in_case_branch() {
    let src = r#"module Main

data MyFin : Nat -> Type where
  MyFZ : MyFin (S k)
  MyFS : MyFin k -> MyFin (S k)

toNat : MyFin n -> Nat
toNat MyFZ = Z
toNat (MyFS k) = S (toNat k)

data MyIsJust : Maybe a -> Type where
  ItIsJust : MyIsJust (Just x)

fromJust : (v : Maybe a) -> (0 _ : MyIsJust v) -> a
fromJust (Just x) ItIsJust = x
"#;
    compile_one("Main.idr", src, false).expect("GADT index refinement in case branch");
}

/// The directory with `prelude` and `base` of the standard library of Idris 2, which
/// `sh scripts/fetch-lang-libs.sh idris2-std` writes. CI fails without it (ADR 0323).
fn idris2_std_dir() -> Option<std::path::PathBuf> {
    let dir = std::env::var_os("IDRIS2_LIBS_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join(".std-libs"),
        std::path::PathBuf::from,
    );
    if dir.join("prelude").is_dir() && dir.join("base").is_dir() {
        return Some(dir);
    }
    let missing = format!(
        "no standard library of Idris 2 in {}: run `sh scripts/fetch-lang-libs.sh idris2-std`",
        dir.display()
    );
    assert!(std::env::var_os("CI").is_none(), "{missing}");
    eprintln!("skipping: {missing}");
    None
}

/// The files whose forms have no lowering yet are those of the roster, no more and no less, and
/// each of them fails for such a form alone (ADR 0323 I6). When the roster is empty, all the 150
/// files compile again as ADR 0116 requires.
#[test]
fn adr0116_i6_a2_idris2_stdlib_150_files_compile() {
    const ROSTER: &str = include_str!("unsupported-std-files.txt");
    /// The errors for a form that has no lowering (ADR 0307, 0323).
    const FORMS: [&str; 5] = [
        ": unsupported expression `",
        ": unsupported pattern `",
        ": unsupported operator `",
        ": unsupported literal `",
        ": cannot determine the value of `",
    ];
    let Some(root) = idris2_std_dir() else {
        return;
    };
    let mut files = Vec::new();
    let mut stack = vec![root.join("prelude"), root.join("base")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("read_dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "idr") {
                files.push(path);
            }
        }
    }
    files.sort();
    assert_eq!(files.len(), 150, "expected 150 Idris2 stdlib files");
    let compile = |path: &std::path::PathBuf| {
        // Git on Windows may write CRLF.
        let src = std::fs::read_to_string(path)
            .expect("read idr")
            .replace("\r\n", "\n");
        let name = path
            .strip_prefix(&root)
            .expect("inside the library")
            .to_string_lossy()
            .replace('\\', "/");
        let error = compile_one(&name, &src, false).err()?;
        Some((name, error))
    };
    // In a debug build, one thread needs two minutes for all the files.
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let failures: Vec<(String, String)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|first| {
                let files = files.iter().skip(first).step_by(threads);
                scope.spawn(|| files.filter_map(&compile).collect::<Vec<_>>())
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|worker| worker.join().expect("compile a part of the library"))
            .collect()
    });
    let other: Vec<String> = failures
        .iter()
        .filter(|(_, error)| !FORMS.iter().any(|form| error.contains(form)))
        .map(|(name, error)| format!("{name}: {error}"))
        .collect();
    let failed: BTreeSet<String> = failures.into_iter().map(|(name, _)| name).collect();
    assert!(
        other.is_empty(),
        "errors that are not a form without a lowering:\n{}",
        other.join("\n")
    );
    let roster: BTreeSet<String> = ROSTER.lines().map(str::to_string).collect();
    let list = |a: &BTreeSet<String>, b: &BTreeSet<String>| {
        a.difference(b).cloned().collect::<Vec<_>>().join("\n")
    };
    assert!(
        failed == roster,
        "files that fail but are not in tests/unsupported-std-files.txt:\n{}\n\
         files that compile, to remove from tests/unsupported-std-files.txt:\n{}",
        list(&failed, &roster),
        list(&roster, &failed)
    );
}
