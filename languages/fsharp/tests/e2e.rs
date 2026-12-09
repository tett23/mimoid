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
