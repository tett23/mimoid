//! ADR 0316: an assignment changes the place that it names, for every name of the value.
//!
//! The expected output is that of .NET SDK 8.0.428 (`dotnet run`), except where a test says that
//! the ADR decides otherwise.

use mimoid::frontend_ir::{FrontendCoreModule, FrontendExpr, PrimOp};
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization,
};
use std::path::Path;

fn compile(files: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let files: Vec<(&Path, &str)> = files.iter().map(|&(p, s)| (Path::new(p), s)).collect();
    compile_program(&FRONTEND, &files)
}

#[track_caller]
fn assert_prints(source: &str, expected: &str) {
    let mods = compile(&[("Main.fs", source)]).expect("compile F#");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

/// The error of `source` is at the mark `§`.
#[track_caller]
fn assert_error(marked: &str, expected: &str) {
    let (before, after) = marked.split_once('§').expect("a mark");
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap_or(before).chars().count() + 1;
    let error = compile(&[("Main.fs", &format!("{before}{after}"))]).expect_err(marked);
    assert_eq!(error, format!("Main.fs:{line}:{column}: {expected}"));
}

#[test]
fn adr0316_i1_aliases_see_an_assignment() {
    assert_prints(
        r#"module Main

type R = { mutable A: int; B: int }

type Node = { Name: int; mutable Next: Node option }

type Counter(start: int) =
  let mutable count = start
  member val N = 1 with get, set
  member val Fixed = start * 2
  member _.Count
    with get () = count
    and set v = count <- v * 10

[<EntryPoint>]
let main _ =
  let r = { A = 1; B = 2 }
  let q = r
  q.A <- 5
  printfn "%d %d" r.A r.B
  let bump () = r.A <- r.A + 1
  bump ()
  bump ()
  printfn "%d" q.A
  let one = { Name = 1; Next = None }
  let two = { Name = 2; Next = Some one }
  one.Next <- Some two
  match one.Next with
  | Some n ->
    match n.Next with
    | Some m -> printfn "%d %d" n.Name m.Name
    | None -> printfn "none"
  | None -> printfn "none"
  let c = Counter 3
  let d = c
  d.N <- c.N + 4
  d.Count <- 2
  printfn "%d %d %d" c.N c.Fixed c.Count
  let cell = ref 1
  let same = cell
  same := !cell + 1
  same.Value <- cell.Value * 10
  cell.contents <- cell.contents + 1
  printfn "%d %d %d" !cell same.Value same.contents
  0
"#,
        "5 2\n7\n2 1\n5 6 20\n21 21 21\n",
    );
}

#[test]
fn adr0316_i2_copies_do_not_share_mutable_fields() {
    assert_prints(
        r#"module Main

type R = { mutable A: int; mutable B: int; C: int }

[<EntryPoint>]
let main _ =
  let r = { A = 1; B = 2; C = 3 }
  let q = { r with B = 4 }
  q.A <- 5
  r.A <- 9
  q.B <- 6
  printfn "%d %d %d" q.A q.B q.C
  printfn "%d %d %d" r.A r.B r.C
  0
"#,
        "5 6 3\n9 2 3\n",
    );
}

/// Patterns, comparisons and texts read the value in the cell.
#[test]
fn adr0316_i3_patterns_read_the_field_once() {
    assert_prints(
        r#"module Main

type R = { mutable A: int; B: string }

type Other = { mutable C: float }

let first r = match r with { A = 1 } -> "one" | { A = a; B = b } -> b + string a

[<EntryPoint>]
let main _ =
  let r = { A = 1; B = "b" }
  let old =
    match r with
    | { A = a } ->
      r.A <- 9
      a
  printfn "%d %d" old r.A
  printfn "%s %s" (first r) (first { r with A = 1 })
  printfn "%b %b" (r = { A = 9; B = "b" }) (r < { A = 8; B = "c" })
  printfn "%A" { C = 1.5 }
  printfn "%b" (ref 1 = ref 1)
  printfn "%A" (ref 5)
  0
"#,
        "1 9\nb9 one\ntrue false\n{ C = 1.5 }\ntrue\n{ contents = 5 }\n",
    );
}

#[test]
fn adr0316_i4_struct_assignment_changes_one_place() {
    assert_prints(
        r#"module Main

[<Struct>]
type P = { mutable X: int; Y: int }

[<Struct>]
type Pair = { mutable First: P; Tag: int }

type R = { mutable P: P; mutable X: int }

[<EntryPoint>]
let main _ =
  let mutable p = { X = 1; Y = 2 }
  let q = p
  p.X <- 5
  printfn "%d %d %d" p.X p.Y q.X
  let ps = [| { X = 1; Y = 0 }; { X = 3; Y = 0 } |]
  for i in 0 .. 1 do
    ps.[i].X <- ps.[i].X * 10
  printfn "%d %d" ps.[0].X ps.[1].X
  let r = { R.P = p; X = 0 }
  let before = r.P
  r.P.X <- 7
  r.X <- 8
  printfn "%d %d %d %d" r.P.X before.X p.X r.X
  let mutable pair = { First = p; Tag = 1 }
  let old = pair
  pair.First.X <- 6
  printfn "%d %d %d" pair.First.X pair.Tag old.First.X
  0
"#,
        "5 2 1\n10 30\n7 5 5 8\n6 1 5\n",
    );
}

#[test]
fn adr0316_i5_receiver_index_and_value_run_once_in_order() {
    assert_prints(
        r#"module Main

type R = { mutable A: int }

[<Struct>]
type P = { mutable X: int }

type Table() =
  let items = [| 0; 0 |]
  member _.Item
    with get (i: int) = items.[i]
    and set (i: int) (v: int) = items.[i] <- v
  member _.At
    with get () = items.[1]
    and set v = items.[1] <- v

let say (what: string) x =
  printfn "%s" what
  x

[<EntryPoint>]
let main _ =
  let r = { A = 1 }
  (say "recv" r).A <- say "rhs" 5
  let a = [| 1; 2 |]
  (say "array" a).[say "index" 1] <- say "value" 7
  let ps = [| { X = 1 } |]
  (say "structs" ps).[say "at" 0].X <- say "field" 3
  let t = Table()
  (say "table" t).[say "key" 0] <- say "item" 4
  (say "property" t).At <- say "set" 6
  let b = [| 1; 2; 3 |]
  (say "slice" b).[say "from" 0 .. say "to" 1] <- say "items" [| 8; 9 |]
  printfn "%d %d %d %d %d" r.A a.[1] ps.[0].X t.[0] t.[1]
  printfn "%d %d %d" b.[0] b.[1] b.[2]
  0
"#,
        "recv\nrhs\narray\nindex\nvalue\nstructs\nat\nfield\ntable\nkey\nitem\nproperty\nset\n\
         slice\nfrom\nto\nitems\n5 7 3 4 6\n8 9 3\n",
    );
}

#[test]
fn adr0316_i6_unknown_targets_are_errors() {
    let struct_p = "[<Struct>]\ntype P = { mutable X: int }\n";
    let target = |text: &str| format!("unsupported assignment target `{text}`");
    let cases = [
        ("let f g (x: int) = §g(x) <- 1".to_owned(), "g(x)"),
        ("let f x =\n  §x <- 1".to_owned(), "x"),
        (
            "type R = { X: int }\nlet f (r: R) = §r.X <- 1".to_owned(),
            "r.X",
        ),
        ("let f (a: int[]) = §a.[1..] <- a".to_owned(), "a.[1..]"),
        ("let f (s: string) = §s.[0] <- 'a'".to_owned(), "s.[0]"),
        (
            format!("{struct_p}let f (g: unit -> P) = §(g ()).X <- 1"),
            "(g ()).X",
        ),
        (
            "[<Struct>]\ntype P =\n  { mutable X: int }\n  member this.Set() = §this.X <- 1"
                .to_owned(),
            "this.X",
        ),
    ];
    for (source, text) in cases {
        assert_error(&source, &target(text));
    }
    // .NET writes the name of the type.
    assert_error(
        "module Main\nlet f (r: int ref) = §string r",
        "unsupported `string` of the type `ref int`",
    );
    // Another type has the field, so only the value tells that the place is unknown.
    let source = format!(
        "module Main\n{struct_p}type R = {{ mutable X: int; Y: int }}\nlet make () : P = {{ X = 1 }}\n\
         [<EntryPoint>]\nlet main _ =\n  let r = {{ X = 1; Y = 2 }}\n  r.X <- 3\n  \
         printfn \"%d\" r.X\n  (make ()).X <- 1\n  printfn \"no\"\n  0\n"
    );
    let mods = compile(&[("Main.fs", &source)]).expect("compile");
    assert_e2e_stops_after(&mods, "3\n11:3: `X` of this value cannot be assigned\n");
}

/// The file with the entry point is computed first, and the others when one of their values is
/// first read or written. The order is that of .NET.
#[test]
fn adr0316_i7_top_level_values_run_once_per_file() {
    let a = r#"module A

let v =
  printfn "A.v"
  5

module Inner =
  let w =
    printfn "A.w"
    v + 1

let mutable m =
  printfn "A.m"
  Inner.w

let readV () = v

let empty = []

do printfn "A.do"
"#;
    let b = r#"module B

let unused =
  printfn "B.unused"
  1

let twice x = x * 2
"#;
    let main = r#"module Main

type T() =
  static member val Count = 1 with get, set

type R = { mutable A: int }

[<Struct>]
type P = { mutable X: int }

let r = { A = 1 }
let items = [| 3; 4 |]
let mutable n = 1
let mutable p = { X = 1 }

let first =
  printfn "Main.first"
  n + 1

let add () =
  n <- n + 1
  r.A <- r.A + n
  items.[0] <- 5

[<EntryPoint>]
let main _ =
  printfn "main"
  printfn "%d" (B.twice 4)
  printfn "%b" (List.isEmpty A.empty)
  printfn "before"
  printfn "%d" (A.readV ())
  printfn "%d %d" A.m A.v
  A.m <- A.m + 10
  printfn "%d" A.m
  add ()
  add ()
  printfn "%d %d %d %d" n r.A items.[0] first
  let q = p
  p.X <- 7
  printfn "%d %d" p.X q.X
  T.Count <- T.Count + 4
  printfn "%d" T.Count
  0
"#;
    let expected = "Main.first\nmain\n8\ntrue\nbefore\nA.v\nA.w\nA.m\nA.do\n5\n6 5\n16\n\
                    3 6 5 2\n7 1\n5\n";
    for files in [
        [("Main.fs", main), ("A.fs", a), ("B.fs", b)],
        [("Main.fs", main), ("B.fs", b), ("A.fs", a)],
    ] {
        let mods = compile(&files).expect("compile");
        assert_e2e_without_and_with_optimization(&mods, expected);
    }
}

/// .NET computes the values of a `module rec` when they are first read, and writes `later`. The
/// ADR stops here instead.
#[test]
fn adr0316_i7_a_value_that_is_not_computed_stops() {
    let source = r#"module rec Main

let first = second () + 1
let second () = later
let later =
  printfn "later"
  1

[<EntryPoint>]
let main _ = first
"#;
    let mods = compile(&[("Main.fs", source)]).expect("compile");
    assert_e2e_stops_after(
        &mods,
        "the value `Main__later` is used before it is computed\n",
    );
    assert_error(
        "module Main\nlet x = [| 1 |]\nlet f () = §x <- x\n",
        "unsupported assignment target `x`",
    );
}

#[test]
fn adr0316_a1_programs_print_as_in_the_reference() {
    assert_prints(
        r#"module Main

type R = { mutable Xs: int[] }

[<EntryPoint>]
let main _ =
  let a = [| 1; 2; 3; 4 |]
  a.[1..2] <- [| 8; 9 |]
  a.[2..1] <- [| 5 |]
  printfn "%d %d %d %d" a.[0] a.[1] a.[2] a.[3]
  let r = { Xs = [| 3; 4 |] }
  r.Xs.[0] <- 5
  let nested = [| [| 1 |]; [| 7 |] |]
  nested.[1].[0] <- 5
  printfn "%d %d" r.Xs.[0] nested.[1].[0]
  0
"#,
        "1 8 9 4\n5 5\n",
    );
}

/// A slice that does not fit writes nothing, and a slice of the same array is the one before the
/// write. ADR 0316 decides both: .NET SDK 8.0.428 writes the items one by one, prints
/// `1 1 1 1` for the second line, and has written `5 6 5 6` at the end.
#[test]
fn adr0316_i6_slices_are_written_as_a_whole_or_not() {
    assert_prints(
        r#"module Main

let show (a: int[]) = printfn "%d %d %d %d" a.[0] a.[1] a.[2] a.[3]

let attempt f =
  try
    f ()
    printfn "written"
  with _ -> printfn "failed"

[<EntryPoint>]
let main _ =
  let a = [| 1; 8; 9; 4 |]
  show a
  a.[1..3] <- a
  show a
  attempt (fun () -> a.[0..2] <- [| 5; 6 |])
  attempt (fun () -> a.[2..4] <- [| 5; 6; 7 |])
  show a
  0
"#,
        "1 8 9 4\n1 1 8 9\nfailed\nfailed\n1 1 8 9\n",
    );
}

/// `ir` with the number at the end of each name replaced by the order in which the names appear.
fn renumbered(ir: &str) -> String {
    let mut seen: Vec<&str> = Vec::new();
    let mut parts = Vec::new();
    for (i, part) in ir.split('"').enumerate() {
        let stem = part.trim_end_matches(|c: char| c.is_ascii_digit());
        if i % 2 == 0 || stem.len() == part.len() || !stem.ends_with('_') {
            parts.push(part.to_owned());
            continue;
        }
        let n = seen
            .iter()
            .position(|name| *name == part)
            .unwrap_or_else(|| {
                seen.push(part);
                seen.len() - 1
            });
        parts.push(format!("{stem}{n}"));
    }
    parts.join("\"")
}

/// `body` without the integer kinds, which ADR 0471 added to the operations later.
fn without_kinds(body: &FrontendExpr) -> String {
    let text = format!("{body:#?}\n");
    let lines = text.split_inclusive('\n');
    lines.filter(|l| l.trim() != "kind: Unresolved,").collect()
}

/// Records without a `mutable` field are built, copied and read without cells.
#[test]
fn adr0316_i12_programs_without_mutation_are_unchanged() {
    let source = r#"module Main

type R = { A: int; B: int }

let rec go (r: R) n = if n = 0 then r.A else go { r with A = r.A + r.B } (n - 1)

[<EntryPoint>]
let main _ =
  printfn "%d" (go { A = 0; B = 2 } 5)
  0
"#;
    let mods = compile(&[("Main.fs", source)]).expect("compile");
    let is_cell = |e: &FrontendExpr| {
        let text = format!("{e:?}");
        [PrimOp::RefNew, PrimOp::RefGet, PrimOp::RefSet]
            .iter()
            .any(|op| text.contains(&format!("{op:?}")))
    };
    // The functions that change strings to UTF-8 count bytes in cells (ADR 0321).
    let funcs = mods.iter().flat_map(|m| &m.funcs);
    let funcs: Vec<_> = funcs.filter(|f| !f.name.starts_with("__utf16_")).collect();
    assert!(funcs.iter().all(|f| !is_cell(&f.body)));
    assert!(funcs.iter().all(|f| !f.name.starts_with("__Ref")));
    // The function as it was at `d7b9095a`, before ADR 0316 came to this frontend, up to the numbers in the names.
    let go = mods[0]
        .funcs
        .iter()
        .find(|f| f.name == "Main__go")
        .expect("Main__go");
    assert_eq!(
        renumbered(&without_kinds(&go.body)),
        renumbered(include_str!("adr0316_unchanged.ir"))
    );
    assert_e2e_without_and_with_optimization(&mods, "10\n");
}
