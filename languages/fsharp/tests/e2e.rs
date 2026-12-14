use mimoid_fsharp::lower::compile_source;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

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
    let err = compile_source(Path::new("Bad.fs"), "module Bad\nlet x =", true)
        .expect_err("must reject invalid F# syntax");
    assert!(err.contains("syntax error"), "unexpected err: {err}");
}

#[test]
fn fsharp_official_e2e() {
    let m =
        compile_source(Path::new("FsOfficial.fs"), FS_OFFICIAL, true).expect("compile FsOfficial");
    assert_e2e_wasm_and_native(&[m], "1415983\n");
}

#[test]
fn fsharp_multi_module_e2e() {
    let main_m = compile_source(Path::new("FsMain.fs"), FS_MAIN, true).expect("compile FsMain");
    let lib_m = compile_source(Path::new("FsLib.fs"), FS_LIB, false).expect("compile FsLib");
    let prs_m =
        compile_source(Path::new("FsParser.fs"), FS_PARSER, false).expect("compile FsParser");
    assert_e2e_wasm_and_native(&[main_m, lib_m, prs_m], "800099\n");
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
    let m = compile_source(Path::new("FsPipe.fs"), src, true).expect("compile FsPipe");
    assert_e2e_wasm_and_native(&[m], "22\nok\n");
}

// ADR 0051: unsupported declarations are reported, not silently dropped.

fn adr0051_assert_unsupported(src: &str, line: usize, col: usize, kind: &str) {
    let err = compile_source(Path::new("Adr0051.fs"), src, true)
        .expect_err("must report an unsupported declaration");
    let want = format!("{line}:{col}: unsupported declaration `{kind}`");
    assert!(err.contains(&want), "want `{want}`, got: {err}");
}

fn adr0051_fn_names(src: &str, is_entry: bool) -> Vec<String> {
    let m = compile_source(Path::new("Adr0051.fs"), src, is_entry).expect("compile");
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

const ADR0051_A2_SRC: &str = "namespace N\n\nmodule M =\n    let f x = x + 1\n";

#[test]
fn adr0051_i1_namespace_is_reported() {
    adr0051_assert_unsupported(ADR0051_A2_SRC, 1, 1, "Namespace");
}

#[test]
fn adr0051_i1_headerless_file_is_reported() {
    adr0051_assert_unsupported("let f x = x + 1\n", 1, 1, "ModuleDeclsAt");
}

#[test]
fn adr0051_i1_nested_module_is_reported() {
    adr0051_assert_unsupported(
        "module A\n\nmodule B =\n    let f x = x + 1\n",
        3,
        1,
        "ModuleDefn",
    );
}

#[test]
fn adr0051_i1_exception_is_reported() {
    adr0051_assert_unsupported("module A\n\nexception Boom of int\n", 3, 1, "ExceptionDefn");
}

#[test]
fn adr0051_i1_top_do_is_reported() {
    adr0051_assert_unsupported("module A\n\ndo printfn \"hi\"\n", 3, 1, "SeqItem");
}

#[test]
fn adr0051_i1_top_expr_is_reported() {
    adr0051_assert_unsupported("module A\n\nprintfn \"hi\"\n", 3, 1, "SeqItem");
}

#[test]
fn adr0051_i1_type_member_is_reported() {
    adr0051_assert_unsupported(
        "module A\n\ntype P =\n    { X: int }\n    member this.Twice = this.X * 2\n",
        3,
        6,
        "TypeDefn",
    );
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
    adr0051_assert_unsupported("module A\n\nlet () = printfn \"hi\"\n", 3, 5, "Binding");
}

#[test]
fn adr0051_i1_unsupported_after_lowered_is_reported() {
    adr0051_assert_unsupported(
        "module A\n\nlet f x = x + 1\n\nexception Boom of int\n",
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
    // Recorded before ADR 0051 was implemented.
    let cases: [(&str, bool, &[&str]); 4] = [
        (
            FS_OFFICIAL,
            true,
            &[
                "FsOfficial__tak",
                "FsOfficial__isSafe_4",
                "FsOfficial__search_16",
                "FsOfficial__queensCount",
                "FsOfficial__sieveSum",
                "FsOfficial__newtonSqrt",
                "FsOfficial__tryTest",
                "FsOfficial__main_entry0",
                "FsOfficial__main",
                "mimoid_entry",
            ],
        ),
        (
            FS_LIB,
            false,
            &[
                "FsLib__makeBlack",
                "FsLib__balance",
                "FsLib__ins",
                "FsLib__insert",
                "FsLib__lookup",
                "FsLib__stepState",
                "FsLib__runContainersState",
            ],
        ),
        (
            FS_PARSER,
            false,
            &[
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
            true,
            &["FsMain__main_entry0", "FsMain__main", "mimoid_entry"],
        ),
    ];
    for (src, is_entry, want) in cases {
        assert_eq!(adr0051_fn_names(src, is_entry), want);
    }
}

#[test]
fn adr0051_i3_first_of_two_unsupported_is_reported() {
    adr0051_assert_unsupported(
        "module A\n\nexception Boom of int\n\nmodule B =\n    let f x = x\n",
        3,
        1,
        "ExceptionDefn",
    );
    adr0051_assert_unsupported(
        "module A\n\nmodule B =\n    let f x = x\n\nexception Boom of int\n",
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
        "fsharp: {}:1:1: unsupported declaration `Namespace`",
        src.display()
    );
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}
