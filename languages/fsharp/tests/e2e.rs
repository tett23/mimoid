use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::{FRONTEND, collect_interface, compile_source, parse};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::names::NameEnv;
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

const FS_OFFICIAL: &str = r#"module FsOfficial

let rec tak (x: int) (y: int) (z: int) : int =
  if y >= x then z
  else tak (tak (x - 1) y z) (tak (y - 1) z x) (tak (z - 1) x y)

let queensCount (n: int) : int =
  let rec isSafe col delta placed =
    match placed with
    | [] -> true
    | q :: rest -> q <> col && abs (q - col) <> delta && isSafe col (delta + 1) rest
  let rec search row placed =
    if row = n then 1
    else
      let mutable c = 0
      let mutable total = 0
      while c < n do
        if isSafe c 1 placed then total <- total + search (row + 1) (c :: placed)
        c <- c + 1
      total
  search 0 []

let sieveSum (limit: int) : int =
  let arr = Array.zeroCreate<int> (limit + 1)
  for i = 0 to limit do
    arr.[i] <- 1
  let mutable p = 2
  while p * p <= limit do
    if arr.[p] = 1 then
      let mutable k = p * p
      while k <= limit do
        arr.[k] <- 0
        k <- k + p
    p <- p + 1
  let mutable acc = 0
  for q = 2 to limit do
    if arr.[q] = 1 then acc <- acc + q
  acc

let rec newtonSqrt (x: float) (g: float) (k: int) : int =
  if k = 0 then int (round g)
  else newtonSqrt x (0.5 * (g + x / g)) (k - 1)

let tryTest (x: int) : int =
  try
    if x < 0 then failwith "neg"
    x * 2
  with _ -> 77

[<EntryPoint>]
let main _ =
  let t = tak 18 12 6
  let q = queensCount 8
  let s = sieveSum 113
  let sq = newtonSqrt 2000000000000.0 2000000000000.0 25
  let ex = tryTest -5
  printfn "%d" (t + q + s + sq + ex)
  0
"#;

const FS_LIB: &str = r#"module FsLib

type Color = R | B
type RBTree = Leaf | Node of Color * RBTree * int * int * RBTree

let makeBlack t =
  match t with
  | Leaf -> Leaf
  | Node(_, l, k, v, r) -> Node(B, l, k, v, r)

let balance col l k v r =
  match col, l, r with
  | B, Node(R, Node(R, a, xk, xv, b), yk, yv, c), d -> Node(R, Node(B, a, xk, xv, b), yk, yv, Node(B, c, k, v, d))
  | B, Node(R, a, xk, xv, Node(R, b, yk, yv, c)), d -> Node(R, Node(B, a, xk, xv, b), yk, yv, Node(B, c, k, v, d))
  | B, a, Node(R, Node(R, b, yk, yv, c), zk, zv, d) -> Node(R, Node(B, a, k, v, b), yk, yv, Node(B, c, zk, zv, d))
  | B, a, Node(R, b, yk, yv, Node(R, c, zk, zv, d)) -> Node(R, Node(B, a, k, v, b), yk, yv, Node(B, c, zk, zv, d))
  | _ -> Node(col, l, k, v, r)

let rec ins k v t =
  match t with
  | Leaf -> Node(R, Leaf, k, v, Leaf)
  | Node(c, l, tk, tv, r) ->
    if k < tk then balance c (ins k v l) tk tv r
    elif k > tk then balance c l tk tv (ins k v r)
    else Node(c, l, k, v, r)

let insert k v t = makeBlack (ins k v t)

let rec lookup k t =
  match t with
  | Leaf -> 0
  | Node(_, l, tk, tv, r) ->
    if k < tk then lookup k l
    elif k > tk then lookup k r
    else tv

let stepState k st = (st * 2 + k, st + k)

let runContainersState (n: int) : int =
  let mutable tree = Leaf
  let mutable st = 0
  for i = 1 to n do
    let p = stepState i st
    st <- snd p
    tree <- insert i (fst p) tree
  let mutable acc = st
  let mutable k = 1
  while k <= n do
    acc <- acc + lookup k tree
    k <- k + 2
  acc
"#;

const FS_PARSER: &str = r#"module FsParser

type PRes = { Value: int; Pos: int }

let skipWs (s: string) (p: int) : int =
  let mutable i = p
  let n = s.Length
  while i < n && s.[i] = ' ' do
    i <- i + 1
  i

let parseNat (s: string) (p: int) : PRes option =
  let p0 = skipWs s p
  let n = s.Length
  if p0 >= n then None
  else
    let c0 = s.[p0]
    if c0 < '0' || c0 > '9' then None
    else
      let mutable acc = 0
      let mutable i = p0
      while i < n && s.[i] >= '0' && s.[i] <= '9' do
        acc <- acc * 10 + (int s.[i] - int '0')
        i <- i + 1
      Some { Value = acc; Pos = i }

let rec parseFactor (s: string) (p: int) : PRes option =
  let p0 = skipWs s p
  let n = s.Length
  if p0 < n && s.[p0] = '(' then
    match parseExpr s (p0 + 1) with
    | None -> None
    | Some r ->
      let p1 = skipWs s r.Pos
      if p1 < n && s.[p1] = ')' then Some { Value = r.Value; Pos = p1 + 1 }
      else None
  else parseNat s p0

and parseTerm (s: string) (p: int) : PRes option =
  match parseFactor s p with
  | None -> None
  | Some r0 ->
    let mutable acc = r0.Value
    let mutable pos = skipWs s r0.Pos
    let mutable running = true
    while running do
      let n = s.Length
      if pos < n && (s.[pos] = '*' || s.[pos] = '/') then
        let op = s.[pos]
        match parseFactor s (pos + 1) with
        | None -> running <- false
        | Some r1 ->
          acc <- if op = '*' then acc * r1.Value else acc / r1.Value
          pos <- skipWs s r1.Pos
      else running <- false
    Some { Value = acc; Pos = pos }

and parseExpr (s: string) (p: int) : PRes option =
  match parseTerm s p with
  | None -> None
  | Some r0 ->
    let mutable acc = r0.Value
    let mutable pos = skipWs s r0.Pos
    let mutable running = true
    while running do
      let n = s.Length
      if pos < n && (s.[pos] = '+' || s.[pos] = '-') then
        let op = s.[pos]
        match parseTerm s (pos + 1) with
        | None -> running <- false
        | Some r1 ->
          acc <- if op = '+' then acc + r1.Value else acc - r1.Value
          pos <- skipWs s r1.Pos
      else running <- false
    Some { Value = acc; Pos = pos }

let evalExprStr (s: string) : int =
  match parseExpr s 0 with
  | Some r -> r.Value
  | None -> -999999
"#;

const FS_MAIN: &str = r#"module FsMain

[<EntryPoint>]
let main _ =
  let a = FsLib.runContainersState 15
  let b = FsParser.evalExprStr "((12 + 8) * 3 - 6 / 2) + 42"
  printfn "%d" (a * 1000 + b)
  0
"#;

#[test]
fn fsharp_rejects_invalid_syntax() {
    let err = compile_all(&[("Bad.fs", "module Bad\nlet x =")])
        .expect_err("must reject invalid F# syntax");
    assert!(err.contains("syntax error"), "unexpected err: {err}");
}

#[test]
fn fsharp_official_e2e() {
    assert_program_prints(&[("FsOfficial.fs", FS_OFFICIAL)], "1415983\n");
}

#[test]
fn fsharp_multi_module_e2e() {
    assert_program_prints(
        &[
            ("FsMain.fs", FS_MAIN),
            ("FsLib.fs", FS_LIB),
            ("FsParser.fs", FS_PARSER),
        ],
        "800099\n",
    );
}

#[test]
fn adr0024_i5_fsharp_pipeline_partial_app_e2e() {
    let src = r#"module FsPipe
let add1 x = x + 1
let add a b = a + b
let mul2 x = x * 2
[<EntryPoint>]
let main _ =
    let f = add1 >> mul2
    let r = 5 |> f |> add 10
    printfn "%d" r
    printfn "%s" "ok"
    0
"#;
    assert_program_prints(&[("FsPipe.fs", src)], "22\nok\n");
}

// ADR 0051: unsupported declarations are reported, not silently dropped.

fn adr0051_assert_unsupported(src: &str, line: usize, col: usize, kind: &str) {
    let err =
        compile_one("Adr0051.fs", src, true).expect_err("must report an unsupported declaration");
    let want = format!("{line}:{col}: unsupported declaration `{kind}`");
    assert!(err.contains(&want), "want `{want}`, got: {err}");
}

fn adr0051_fn_names(src: &str, is_entry: bool) -> Vec<String> {
    let m = compile_one("Adr0051.fs", src, is_entry).expect("compile");
    m.funcs.iter().map(|f| f.name.clone()).collect()
}

fn adr0051_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0051_fsharp_{}_{tag}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

const ADR0051_A2_SRC: &str = "namespace N\n\nexception Boom = Bang\n";

#[test]
fn adr0051_i1_namespace_is_reported() {
    adr0051_assert_unsupported(ADR0051_A2_SRC, 3, 1, "ExceptionDefn");
}

#[test]
fn adr0051_i1_headerless_file_is_reported() {
    adr0051_assert_unsupported("exception Boom = Bang\n", 1, 1, "ExceptionDefn");
}

#[test]
fn adr0051_i1_nested_module_is_reported() {
    adr0051_assert_unsupported("module A\n\nmodule B = List\n", 3, 1, "ModuleDefn");
}

#[test]
fn adr0051_i1_exception_is_reported() {
    adr0051_assert_unsupported("module A\n\nexception Boom = Bang\n", 3, 1, "ExceptionDefn");
}

#[test]
fn adr0051_i1_top_do_is_lowered_per_adr0080() {
    let m = compile_one("Adr0051.fs", "module A\n\ndo printfn \"hi\"\n", true)
        .expect("top-level do is lowered per ADR 0080");
    assert!(m.funcs.iter().any(|f| f.name == "__mimoid_init_0"));
}

#[test]
fn adr0051_i1_top_yield_is_reported() {
    adr0051_assert_unsupported("module A\n\nyield 1\n", 3, 1, "SeqItem");
}

#[test]
fn adr0051_i1_type_member_is_lowered_per_adr0080() {
    let m = compile_one(
        "Adr0051.fs",
        "module A\n\ntype P =\n    { X: int }\n    member this.Twice = this.X * 2\n",
        true,
    )
    .expect("type member is lowered per ADR 0080");
    assert!(m.funcs.iter().any(|f| f.name == "A__P__Twice"));
}

#[test]
fn adr0051_i1_extern_is_reported() {
    adr0051_assert_unsupported(
        "module A\n\nextern int puts(string s)\n",
        3,
        1,
        "ExternDecl",
    );
}

#[test]
fn adr0051_i1_unreadable_binding_head_is_reported() {
    adr0051_assert_unsupported("module A\n\nlet Some x = Some 1\n", 3, 5, "Binding");
}

#[test]
fn adr0051_i1_unsupported_after_lowered_is_reported() {
    adr0051_assert_unsupported(
        "module A\n\nlet f x = x + 1\n\nexception Boom = Bang\n",
        5,
        1,
        "ExceptionDefn",
    );
}

#[test]
fn adr0051_i2_empty_source_is_unchanged() {
    assert_eq!(adr0051_fn_names("", true), Vec::<String>::new());
    assert_eq!(adr0051_fn_names("", false), Vec::<String>::new());
}

#[test]
fn adr0051_i2_no_code_only_source_is_unchanged() {
    let src = "module A\n\nopen System\n\ntype Num = int\n\ntype Shape =\n    | Circle of int\n    | Square of int\n\ntype IShape =\n    abstract member Area: int\n\nval f : int -> int\n\n#nowarn \"40\"\n";
    assert_eq!(adr0051_fn_names(src, false), Vec::<String>::new());
}

#[test]
fn adr0051_i2_existing_e2e_sources_are_unchanged() {
    // Recorded before ADR 0051 was implemented. ADR 0052 qualifies the names the lowering
    // generates with the module path and the input index (`FsOfficial__1f0_`); the functions
    // and their order are unchanged. The entry source FS_MAIN is compiled with the files it
    // uses. No types are inferred here, so ADR 0319 checks that `=` compares no sequence.
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], bool, &'a [&'a str]);
    let cases: [Case; 4] = [
        (
            FS_OFFICIAL,
            &[],
            true,
            &[
                "FsOfficial__1f0__rt_has_sequence",
                "FsOfficial__1f0__rt_without_sequence",
                "FsOfficial__tak",
                "FsOfficial__1f0_isSafe_5",
                "FsOfficial__1f0_search_17",
                "FsOfficial__queensCount",
                "FsOfficial__sieveSum",
                "FsOfficial__newtonSqrt",
                "FsOfficial__tryTest",
                "FsOfficial__1f0_main_entry0",
                "FsOfficial__main",
                "mimoid_entry",
            ],
        ),
        (
            FS_LIB,
            &[],
            false,
            &[
                "FsLib__makeBlack",
                "FsLib__balance",
                "FsLib__1f0__rt_has_sequence",
                "FsLib__1f0__rt_without_sequence",
                "FsLib__ins",
                "FsLib__insert",
                "FsLib__lookup",
                "FsLib__stepState",
                "FsLib__runContainersState",
            ],
        ),
        (
            FS_PARSER,
            &[],
            false,
            &[
                "FsParser__1f0__rt_has_sequence",
                "FsParser__1f0__rt_without_sequence",
                "FsParser__skipWs",
                "FsParser__parseNat",
                "FsParser__parseFactor",
                "FsParser__parseTerm",
                "FsParser__parseExpr",
                "FsParser__evalExprStr",
            ],
        ),
        (
            FS_MAIN,
            &[("FsLib.fs", FS_LIB), ("FsParser.fs", FS_PARSER)],
            true,
            &["FsMain__1f0_main_entry0", "FsMain__main", "mimoid_entry"],
        ),
    ];
    for (src, deps, is_entry, want) in cases {
        let names = if deps.is_empty() {
            adr0051_fn_names(src, is_entry)
        } else {
            let mut inputs = vec![("Adr0051.fs", src)];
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
        "module A\n\nexception Boom = Bang\n\nmodule B =\n    let f x = x\n",
        3,
        1,
        "ExceptionDefn",
    );
    adr0051_assert_unsupported(
        "module A\n\nmodule B = List\n\nexception Boom = Bang\n",
        3,
        1,
        "ModuleDefn",
    );
}

#[test]
fn adr0051_i4_dump_cst_exits_zero_on_unsupported() {
    let dir = adr0051_tmp_dir("i4");
    let src = dir.join("N.fs");
    std::fs::write(&src, ADR0051_A2_SRC).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
        .arg(&src)
        .arg("--dump-cst")
        .output()
        .expect("run mimoid-fsharp");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("=== CST") && stdout.contains("Namespace"),
        "stdout: {stdout}"
    );
}

#[test]
fn adr0051_i5_cli_exits_one_without_output() {
    let dir = adr0051_tmp_dir("i5");
    let src = dir.join("N.fs");
    let obj = dir.join("n.o");
    std::fs::write(&src, ADR0051_A2_SRC).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .args(["--emit", "obj"])
        .output()
        .expect("run mimoid-fsharp");
    assert_eq!(out.status.code(), Some(1));
    assert!(!obj.exists(), "output file must not be created");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let want = format!(
        "fsharp: {}:3:1: unsupported declaration `ExceptionDefn`",
        src.display()
    );
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}

// ADR 0052: module-qualified symbols and `open` resolution.

const ADR0052_UTIL: &str = "module Util\n\nlet f x = x + 1\n";

/// A `Main` module whose entry point runs `body` (lines indented by four spaces).
fn adr0052_main(header: &str, body: &str) -> String {
    format!("module Main\n{header}\n[<EntryPoint>]\nlet main _ =\n{body}    0\n")
}

fn adr0052_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "mimoid_adr0052_fsharp_{}_{tag}",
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

const ADR0052_LAMBDA_A: &str = "module A\n\nlet f x =\n    let g = fun y -> y + 1\n    g x\n";
const ADR0052_LAMBDA_B: &str = "module B\n\nlet f x =\n    let g = fun y -> y * 2\n    g x\n";

#[test]
fn adr0052_i1_same_named_functions_and_lambdas_in_two_modules_link() {
    let main = adr0052_main(
        "",
        "    printfn \"%d\" (A.f 1)\n    printfn \"%d\" (B.f 10)\n",
    );
    assert_program_prints(
        &[
            ("Main.fs", &main),
            ("A.fs", ADR0052_LAMBDA_A),
            ("B.fs", ADR0052_LAMBDA_B),
        ],
        "2\n20\n",
    );
}

#[test]
fn adr0052_i1_generated_names_are_qualified_by_module_and_input_index() {
    let main = adr0052_main("", "    printfn \"%d\" (A.f 1)\n");
    let mods = compile_all(&[("Main.fs", &main), ("A.fs", ADR0052_LAMBDA_A)]).expect("compile");
    let names: Vec<&str> = mods
        .iter()
        .flat_map(|m| m.funcs.iter())
        .map(|f| f.name.as_str())
        .collect();
    assert!(names.contains(&"A__f"), "{names:?}");
    assert!(names.contains(&"Main__main"), "{names:?}");
    assert!(names.contains(&"Main__1f0_main_entry0"), "{names:?}");
    assert!(
        names.iter().any(|n| n.starts_with("A__1f1__lam_")),
        "{names:?}"
    );
}

const ADR0052_CTOR_A: &str = "module A\n\ntype t = T of int\n\nlet get v =\n    match v with\n    | T x -> x\n\nlet make x = T x\n";
const ADR0052_CTOR_B: &str = "module B\n\ntype u = T of int * int\n\nlet get v =\n    match v with\n    | T (x, y) -> x + y\n\nlet make x y = T (x, y)\n";

#[test]
fn adr0052_i2_same_named_constructors_with_different_arity_are_distinguished() {
    let main = adr0052_main(
        "",
        "    printfn \"%d\" (A.get (A.make 1) + B.get (B.make 2 3))\n    let a = A.T 5\n    let ra =\n        match a with\n        | A.T x -> x\n    printfn \"%d\" ra\n    let b = B.T (1, 2)\n    let rb =\n        match b with\n        | B.T (x, y) -> x * 10 + y\n    printfn \"%d\" rb\n",
    );
    assert_program_prints(
        &[
            ("Main.fs", &main),
            ("A.fs", ADR0052_CTOR_A),
            ("B.fs", ADR0052_CTOR_B),
        ],
        "6\n5\n12\n",
    );
}

#[test]
fn adr0052_i2_constructor_tags_are_qualified_and_builtins_fixed() {
    let main = adr0052_main("", "    printfn \"%d\" (A.get (A.make 1))\n");
    let mods = compile_all(&[
        ("Main.fs", &main),
        ("A.fs", ADR0052_CTOR_A),
        ("B.fs", ADR0052_CTOR_B),
    ])
    .expect("compile");
    let ctor = |m: &FrontendCoreModule, name: &str| {
        m.ctors
            .iter()
            .find(|c| c.name == name)
            .map(|c| (c.tag, c.arity))
    };
    let a = ctor(&mods[1], "A__t__T").expect("A__t__T");
    let b = ctor(&mods[2], "B__u__T").expect("B__u__T");
    assert_eq!(a.1, 1);
    assert_eq!(b.1, 2);
    assert_ne!(a.0, b.0);
    for m in &mods {
        assert!(ctor(m, "T").is_none());
        assert_eq!(ctor(m, "None"), Some((102, 0)));
        assert_eq!(ctor(m, "Some"), Some((103, 1)));
        assert_eq!(ctor(m, "_Cons"), Some((101, 2)));
    }
}

#[test]
fn adr0052_i3_unresolved_function_reports_line_and_column() {
    let main = adr0052_main("", "    printfn \"%d\" (g 1)\n");
    adr0052_assert_error(&[("Main.fs", &main)], "Main.fs:5:19: unresolved name `g`");
}

#[test]
fn adr0052_i3_reference_to_another_file_alone_is_unresolved() {
    let main = adr0052_main("open Util\n", "    printfn \"%d\" (f 41)\n");
    adr0052_assert_error(&[("Main.fs", &main)], "Main.fs:2:1: unknown module `Util`");
    let main = adr0052_main("", "    printfn \"%d\" (Util.f 41)\n");
    adr0052_assert_error(
        &[("Main.fs", &main)],
        "Main.fs:5:19: unresolved name `Util.f`",
    );
}

#[test]
fn adr0052_i3_unresolved_qualified_name_and_value_are_reported() {
    let main = adr0052_main("", "    printfn \"%d\" (Util.g 41)\n");
    adr0052_assert_error(
        &[("Main.fs", &main), ("Util.fs", ADR0052_UTIL)],
        "Main.fs:5:19: unresolved name `Util.g`",
    );
    let main = adr0052_main("", "    printfn \"%d\" y\n");
    adr0052_assert_error(&[("Main.fs", &main)], "Main.fs:5:18: unresolved name `y`");
}

#[test]
fn adr0052_i3_unresolved_name_inside_match_arm_is_reported() {
    let main = adr0052_main(
        "",
        "    let r =\n        match 1 with\n        | _ -> g 1\n    printfn \"%d\" r\n",
    );
    adr0052_assert_error(&[("Main.fs", &main)], "Main.fs:7:16: unresolved name `g`");
}

#[test]
fn adr0052_i3_unresolved_constructor_pattern_is_reported() {
    let main = adr0052_main(
        "",
        "    let r =\n        match Some 1 with\n        | Foo x -> x\n        | _ -> 0\n    printfn \"%d\" r\n",
    );
    adr0052_assert_error(&[("Main.fs", &main)], "Main.fs:7:11: unresolved name `Foo`");
}

#[test]
fn adr0052_i3_cli_reports_unresolved_name_with_file() {
    let dir = adr0052_tmp_dir("i3_cli");
    let src = dir.join("Main.fs");
    let exe = dir.join("m");
    std::fs::write(&src, adr0052_main("", "    printfn \"%d\" (f 41)\n")).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-fsharp"))
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run mimoid-fsharp");
    assert_eq!(out.status.code(), Some(1));
    assert!(!exe.exists(), "output file must not be created");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let want = format!("fsharp: {}:5:19: unresolved name `f`", src.display());
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}

#[test]
fn adr0052_i3_unknown_module_is_reported_and_stdlib_is_skipped() {
    let main = adr0052_main("open Nope\n", "    printfn \"%d\" 1\n");
    adr0052_assert_error(&[("Main.fs", &main)], "Main.fs:2:1: unknown module `Nope`");
    let main = adr0052_main(
        "open System\nopen System.Collections.Generic\nopen Microsoft.FSharp.Core\nopen FSharp.Core\nopen List\nopen Printf\n",
        "    printfn \"%d\" 1\n",
    );
    assert_program_prints(&[("Main.fs", &main)], "1\n");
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
    let main = adr0052_main("open C\n", "    printfn \"%d\" (h 5)\n");
    let deps = [
        ("A.fs", ADR0052_LAMBDA_A),
        (
            "B.fs",
            "module B\n\nlet g x =\n    let k = fun y -> A.f y * 2\n    k x\n",
        ),
        (
            "C.fs",
            "module C\n\nopen B\n\nlet h x =\n    let k = fun y -> g y + A.f 0\n    k x\n",
        ),
    ];
    let perms = adr0052_permutations(&deps);
    assert_eq!(perms.len(), 6);
    for perm in perms {
        let mut inputs = vec![("Main.fs", main.as_str())];
        inputs.extend(perm);
        assert_program_prints(&inputs, "13\n");
    }
}

#[test]
fn adr0052_i5_a2_qualified_reference_prints_42() {
    let main = adr0052_main("", "    printfn \"%d\" (Util.f 41)\n");
    assert_program_prints(&[("Main.fs", &main), ("Util.fs", ADR0052_UTIL)], "42\n");
}

#[test]
fn adr0052_i5_a2_open_reference_prints_42() {
    let main = adr0052_main("open Util\n", "    printfn \"%d\" (f 41)\n");
    assert_program_prints(&[("Main.fs", &main), ("Util.fs", ADR0052_UTIL)], "42\n");
}

#[test]
fn adr0052_i5_open_brings_constructors_and_values() {
    let main = adr0052_main(
        "open A\n",
        "    let k = f\n    let r =\n        match make 1 with\n        | T x -> x\n    printfn \"%d\" (get (T 7) + r + k 1)\n",
    );
    let a = "module A\n\ntype t = T of int\n\nlet get v =\n    match v with\n    | T x -> x\n\nlet make x = T x\n\nlet f x = x + 100\n";
    assert_program_prints(&[("Main.fs", &main), ("A.fs", a)], "109\n");
}

#[test]
fn adr0052_i5_namespace_of_module_header_resolves_sibling_modules() {
    let util = "module Lib.Util\n\nlet f x = x + 1\n";
    let main =
        "module Lib.Main\n\n[<EntryPoint>]\nlet main _ =\n    printfn \"%d\" (Util.f 41)\n    0\n";
    assert_program_prints(&[("Main.fs", main), ("Util.fs", util)], "42\n");
    let main = adr0052_main("open Lib\n", "    printfn \"%d\" (Util.f 41)\n");
    assert_program_prints(&[("Main.fs", &main), ("Util.fs", util)], "42\n");
    let main = adr0052_main("open Lib.Util\n", "    printfn \"%d\" (f 41)\n");
    assert_program_prints(&[("Main.fs", &main), ("Util.fs", util)], "42\n");
}

#[test]
fn adr0052_i5_local_definition_shadows_open() {
    let main = adr0052_main(
        "open Util\n",
        "    let f x = x * 100\n    printfn \"%d\" (f 2)\n",
    );
    assert_program_prints(&[("Main.fs", &main), ("Util.fs", ADR0052_UTIL)], "200\n");
}

#[test]
fn adr0052_i5_same_module_definition_shadows_open() {
    let main = adr0052_main(
        "open Util\n\nlet f x = x * 10\n",
        "    printfn \"%d\" (f 2)\n",
    );
    assert_program_prints(&[("Main.fs", &main), ("Util.fs", ADR0052_UTIL)], "20\n");
}

#[test]
fn adr0052_i6_later_open_shadows_earlier_open() {
    let a = ("A.fs", "module A\n\nlet f x = x + 1\n");
    let b = ("B.fs", "module B\n\nlet f x = x + 2\n");
    let main = adr0052_main("open A\nopen B\n", "    printfn \"%d\" (f 40)\n");
    assert_program_prints(&[("Main.fs", &main), a, b], "42\n");
    let main = adr0052_main("open B\nopen A\n", "    printfn \"%d\" (f 40)\n");
    assert_program_prints(&[("Main.fs", &main), a, b], "41\n");
}

const ADR0052_PRIVATE_UTIL: &str =
    "module Util\n\nlet private g x = x + 1\n\nlet internal h x = x + 2\n\nlet f x = g x\n";

#[test]
fn adr0052_i7_private_name_is_not_visible_from_another_module() {
    let main = adr0052_main("", "    printfn \"%d\" (Util.g 41)\n");
    adr0052_assert_error(
        &[("Main.fs", &main), ("Util.fs", ADR0052_PRIVATE_UTIL)],
        "Main.fs:5:19: unresolved name `Util.g`",
    );
    let main = adr0052_main("open Util\n", "    printfn \"%d\" (g 41)\n");
    adr0052_assert_error(
        &[("Main.fs", &main), ("Util.fs", ADR0052_PRIVATE_UTIL)],
        "Main.fs:6:19: unresolved name `g`",
    );
}

#[test]
fn adr0052_i7_private_name_is_used_within_its_module_and_internal_is_visible() {
    let main = adr0052_main(
        "",
        "    printfn \"%d\" (Util.f 41)\n    printfn \"%d\" (Util.h 40)\n",
    );
    assert_program_prints(
        &[("Main.fs", &main), ("Util.fs", ADR0052_PRIVATE_UTIL)],
        "42\n42\n",
    );
}

// ADR 0056: namespaces, nested modules and header-less files.

fn adr0056_fn_names(inputs: &[(&str, &str)]) -> Vec<String> {
    compile_all(inputs)
        .expect("compile program")
        .iter()
        .flat_map(|m| m.funcs.iter().map(|f| f.name.clone()))
        .collect()
}

const ADR0056_NS_LIB: &str =
    "namespace A\n\nmodule B =\n    let private p x = x\n    let f x = p x + 1\n";

#[test]
fn adr0056_i1_namespace_nested_module_is_qualified_and_opened() {
    let main = adr0052_main("open A\n", "    printfn \"%d\" (B.f 41)\n");
    let inputs = [("Main.fs", main.as_str()), ("Lib.fs", ADR0056_NS_LIB)];
    assert_program_prints(&inputs, "42\n");
    let names = adr0056_fn_names(&inputs);
    assert!(names.iter().any(|n| n == "A__B__f"), "{names:?}");
    // `namespace rec` and a module nested two levels deep, through the full path.
    let deep = "namespace rec A.R\n\nmodule M =\n    module N =\n        let g x = x * 2\n";
    let main = adr0052_main("", "    printfn \"%d\" (A.R.M.N.g 21)\n");
    assert_program_prints(&[("Main.fs", &main), ("Deep.fs", deep)], "42\n");
    // A `private` name of a nested module is hidden from other modules.
    let main = adr0052_main("open A\n", "    printfn \"%d\" (B.p 41)\n");
    adr0052_assert_error(
        &[("Main.fs", &main), ("Lib.fs", ADR0056_NS_LIB)],
        "Main.fs:6:19: unresolved name `B.p`",
    );
}

#[test]
fn adr0056_i1_headerless_file_is_the_module_of_its_capitalized_stem() {
    let util = "let private g x = x\n\nlet f x = g x + 1\n";
    let main = adr0052_main("", "    printfn \"%d\" (Util.f 41)\n");
    assert_program_prints(&[("Main.fs", &main), ("util.fs", util)], "42\n");
    let names = adr0056_fn_names(&[("Main.fs", &main), ("util.fs", util)]);
    assert!(names.iter().any(|n| n == "Util__f"), "{names:?}");
    let main = adr0052_main("", "    printfn \"%d\" (Util.g 41)\n");
    adr0052_assert_error(
        &[("Main.fs", &main), ("util.fs", util)],
        "Main.fs:5:19: unresolved name `Util.g`",
    );
}

const ADR0056_AUTO_OPEN: &str = "namespace A\n\n[<AutoOpen>]\nmodule X =\n    let f x = x + 1\n\n[<RequireQualifiedAccess>]\nmodule Q =\n    let q x = x * 2\n";

#[test]
fn adr0056_i6_auto_open_module_is_opened_with_its_namespace() {
    let main = adr0052_main(
        "open A\n",
        "    printfn \"%d\" (f 41)\n    printfn \"%d\" (Q.q 21)\n",
    );
    assert_program_prints(
        &[("Main.fs", &main), ("X.fs", ADR0056_AUTO_OPEN)],
        "42\n42\n",
    );
    // Another file of the same namespace uses it without `open`.
    let y = "namespace A\n\nmodule Y =\n    let g x = f x * 2\n";
    let main = adr0052_main("", "    printfn \"%d\" (A.Y.g 20)\n");
    assert_program_prints(
        &[("Main.fs", &main), ("Y.fs", y), ("X.fs", ADR0056_AUTO_OPEN)],
        "42\n",
    );
    // Without opening the namespace, the name is not visible.
    let main = adr0052_main("", "    printfn \"%d\" (f 41)\n");
    adr0052_assert_error(
        &[("Main.fs", &main), ("X.fs", ADR0056_AUTO_OPEN)],
        "Main.fs:5:19: unresolved name `f`",
    );
}

const ADR0056_TWO_NS: &str = "namespace A\n\nmodule M =\n    let f x = x + 1\n\nnamespace B\n\nmodule M =\n    let f x = x + 2\n\nnamespace global\n\nmodule G =\n    let h x = x * 3\n";

#[test]
fn adr0056_i1_two_namespaces_in_one_file_are_two_module_tables() {
    let path = Path::new("Two.fs");
    let cst = parse(ADR0056_TWO_NS).expect("parse");
    let iface = collect_interface(path, &cst, 0).expect("interface");
    let paths: Vec<String> = iface.modules.iter().map(|m| m.path.dotted()).collect();
    for want in ["A", "A.M", "B", "B.M", "G"] {
        assert!(paths.iter().any(|p| p == want), "{paths:?}");
    }
    let main = adr0052_main(
        "",
        "    printfn \"%d\" (A.M.f 40)\n    printfn \"%d\" (B.M.f 40)\n    printfn \"%d\" (G.h 14)\n",
    );
    assert_program_prints(
        &[("Main.fs", &main), ("Two.fs", ADR0056_TWO_NS)],
        "41\n42\n42\n",
    );
}

#[test]
fn adr0056_i2_inner_definition_shadows_outer() {
    let main = "module Main\n\nlet f x = x + 100\nlet k x = x * 10\n\nmodule A =\n    let f x = x + 1\n    let g x = f x\n    let h x = k x\n\n[<EntryPoint>]\nlet main _ =\n    printfn \"%d\" (A.g 41)\n    printfn \"%d\" (A.h 4)\n    printfn \"%d\" (f 0)\n    0\n";
    assert_program_prints(&[("Main.fs", main)], "42\n40\n100\n");
}

#[test]
fn adr0056_i3_qualified_reference_finds_the_innermost_nested_module() {
    let main = "module Main\n\nmodule B =\n    let f x = x + 100\n\nmodule A =\n    module B =\n        let f x = x\n    let g x = B.f x\n\n[<EntryPoint>]\nlet main _ =\n    printfn \"%d\" (A.g 42)\n    printfn \"%d\" (B.f 1)\n    0\n";
    assert_program_prints(
        &[
            ("Main.fs", main),
            ("B.fs", "module B\n\nlet f x = x + 1000\n"),
        ],
        "42\n101\n",
    );
}

#[test]
fn adr0056_i4_open_inside_nested_module_ends_with_it() {
    let m = ("M.fs", "module M\n\nlet f x = x + 1\n");
    let head = "module Main\n\nmodule A =\n    open M\n    let g x = f x\n\n[<EntryPoint>]\nlet main _ =\n";
    let ok = format!("{head}    printfn \"%d\" (A.g 41)\n    0\n");
    assert_program_prints(&[("Main.fs", &ok), m], "42\n");
    let bad = format!("{head}    printfn \"%d\" (f 1)\n    0\n");
    adr0052_assert_error(&[("Main.fs", &bad), m], "Main.fs:9:19: unresolved name `f`");
}

#[test]
fn adr0056_i7_permuting_non_entry_inputs_keeps_the_output() {
    let main = adr0052_main("", "    printfn \"%d\" (C.D.h 5)\n");
    let deps = [
        (
            "A.fs",
            "namespace Lib\n\n[<AutoOpen>]\nmodule Core =\n    let f x = x + 1\n",
        ),
        (
            "B.fs",
            "namespace Lib\n\nmodule G =\n    let g x = f x * 2\n",
        ),
        (
            "c.fs",
            "open Lib\n\nmodule D =\n    let h x = G.g x + f 0\n",
        ),
    ];
    let perms = adr0052_permutations(&deps);
    assert_eq!(perms.len(), 6);
    for perm in perms {
        let mut inputs = vec![("Main.fs", main.as_str())];
        inputs.extend(perm);
        assert_program_prints(&inputs, "13\n");
    }
}

#[test]
fn adr0053_a2_int64_list_and_map() {
    assert_program_prints(
        &[(
            "Main.fs",
            r#"module Main

let rec assocFind k xs =
    match xs with
    | [] -> 0L
    | p :: rest ->
        let k0 = fst p
        let v = snd p
        if k = k0 then v else assocFind k rest

[<EntryPoint>]
let main _ =
    let a = 9223372036854775807L
    let b = (-9223372036854775807L) - 1L
    let c = 34359738376L
    let xs = a :: b :: c :: []
    let m = (1, a) :: (2, b) :: (3, c) :: []
    match xs with
    | x0 :: xs1 ->
        match xs1 with
        | x1 :: xs2 ->
            match xs2 with
            | x2 :: _ ->
                printfn "%d" x0
                printfn "%d" x1
                printfn "%d" x2
                printfn "%d" (assocFind 1 m)
                printfn "%d" (assocFind 2 m)
                printfn "%d" (assocFind 3 m)
            | [] -> printfn "bad"
        | [] -> printfn "bad"
    | [] -> printfn "bad"
    0
"#,
        )],
        "9223372036854775807\n-9223372036854775808\n34359738376\n9223372036854775807\n-9223372036854775808\n34359738376\n",
    );
}

#[test]
fn adr0146_i4_unused_raw_field_is_not_dropped_on_reuse() {
    assert_program_prints(
        &[(
            "Main.fs",
            r#"module Main
[<EntryPoint>]
let main _ =
    let f x = (x % 2L, x / 2L)
    let (a, _) = f 4611686018427387904L
    let (_, d) = f 2L
    printfn "%d %d" a d
    0
"#,
        )],
        "0 1\n",
    );
}
