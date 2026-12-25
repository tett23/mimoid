//! ADR 0298: the lazy values of F#.
//!
//! The expected outputs are those of `dotnet fsi` (.NET SDK 8.0.428).

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, assert_wasip1_fails, outputs_wasm_and_native,
};

const PRELUDE: &str = r#"module Main
let ev (k: int) = printf "ev "; k
let n (k: int) = printf "%d " k
let b (x: bool) = printf "%b " x
let p (s: string) = printf "%s " s
type Cell = { V: int; Next: Lazy<Cell> }
"#;

const MAIN: &str = r#"
[<EntryPoint>]
let main _ =
    run ()
    printfn ""
    0
"#;

/// The program that calls the function `run` of `source` after [`PRELUDE`].
fn try_compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    let source = format!("{PRELUDE}{source}{MAIN}");
    compile_program(&FRONTEND, &[SourceText::utf8("Main.fs", source)])
}

fn compile(source: &str) -> Vec<FrontendCoreModule> {
    try_compile(source).unwrap_or_else(|e| panic!("{e}\n{source}"))
}

fn assert_prints(source: &str, expected: &str) {
    assert_e2e_without_and_with_optimization(&compile(source), expected);
}

#[test]
fn adr0298_i1_unused_values_are_not_evaluated() {
    assert_prints(
        r#"let _top = lazy (ev 1)
let rec from k = { V = k; Next = lazy (from (k + 1)) }
let rec nth (c: Cell) k = if k = 0 then c.V else nth (c.Next.Force()) (k - 1)
let c0 = lazy (from 0)
let choose (c: bool) (x: Lazy<int>) (y: Lazy<int>) = if c then x.Value else y.Value
let run () =
    let _x = lazy (ev 1)
    p "unused"
    let _y = Lazy<int>.Create(fun () -> ev 1)
    p "unused"
    n (nth (from 0) 5)
    n (choose true (lazy (ev 1)) (lazy (failwith "not used")))
    let x = lazy (ev 1)
    b (x = x)
    b (lazy (ev 1) = x)
    b ({ V = 1; Next = c0 } = { V = 1; Next = c0 })
    b ({ V = 1; Next = c0 } = { V = 1; Next = lazy (from 0) })
    b ((1, x) = (1, x))
    b ([ x ] = [ lazy (ev 1) ])
"#,
        "unused unused 5 ev 1 true false true false true false \n",
    );
}

#[test]
fn adr0298_i2_values_are_evaluated_once() {
    assert_prints(
        r#"let top = lazy (ev 7)
let run () =
    let x = lazy (ev 1)
    n (x.Force() + x.Value + x.Force ())
    n (top.Value + top.Value)
    let y = Lazy<int>.Create(fun () -> ev 2)
    n (y.Value + y.Value)
    let z = System.Lazy<int>.Create (fun () -> ev 3)
    n (z.Value + z.Force())
    let w = lazy (ev 4)
    match w with
    | Lazy 3 -> p "three"
    | Lazy k -> n k
    b w.IsValueCreated
    let both (Lazy a) (Lazy c) = a + c
    n (both w (lazy 5))
    let v = lazy 6
    b v.IsValueCreated
    n v.Value
    b v.IsValueCreated
    let fs = [ lazy (ev 1); lazy (ev 2) ]
    n (List.sum (List.map (fun (l: Lazy<int>) -> l.Value) fs))
    n (List.sum (List.map (fun (l: Lazy<int>) -> l.Value) fs))
    let made = List.map Lazy<int>.Create [ (fun () -> ev 8); (fun () -> ev 9) ]
    for l in made do n (l.Force())
    let text = lazy (p "ev"; "text")
    p (text.Value + text.Value)
    let real = lazy (p "ev"; 1.5)
    printf "%.2f " (real.Value * 2.0)
    let pair = lazy (p "ev"; (1, "a"))
    match pair with Lazy (i, s) -> n i; p s
    printf "%A " pair.Value
    let force = x.Force
    n (force ())
    match Some (lazy (ev 5)) with
    | Some (Lazy 5) -> p "five"
    | _ -> p "other"
"#,
        "ev 3 ev 14 ev 4 ev 6 ev 4 true 9 false 6 true ev ev 3 3 ev 8 ev 9 ev texttext ev 3.00 ev 1 a (1, \"a\") 1 ev five \n",
    );
}

#[test]
fn adr0298_i3_errors_are_raised_where_the_value_is_used() {
    assert_prints(
        r#"let run () =
    let x = lazy (if ev 1 = 1 then failwith "bad" else 2)
    let get () = try n (x.Force()) with e -> p (e.Message)
    p "made"
    get ()
    get ()
    b x.IsValueCreated
    (try (match x with Lazy k -> n k) with e -> p (e.Message))
    let y = Lazy<int>.Create(fun () -> n 0; failwith "create")
    (try n y.Value with e -> p (e.Message))
    (try n y.Value with e -> p (e.Message))
"#,
        "made ev bad bad false bad 0 create create \n",
    );
}

/// The exception that a computation raised is raised again, with its type and its fields.
#[test]
fn adr0298_i3_the_same_exception_is_raised_again() {
    assert_prints(
        r#"exception Bad of int * string
let run () =
    let x = lazy (if ev 1 = 1 then raise (System.InvalidOperationException "bad") else 2)
    let kind (l: Lazy<int>) =
        try n (l.Force())
        with
        | :? System.InvalidOperationException as e -> p ("invalid " + e.Message)
        | Bad (k, s) -> n k; p s
        | Failure s -> p ("failure " + s)
        | e -> p "other"
    p "made"
    kind x
    kind x
    b x.IsValueCreated
    let y = lazy (raise (Bad (ev 2, "two")))
    kind y
    kind y
    let z = lazy (failwith "three")
    kind z
    kind z
    let w = lazy (ev 4 / (ev 0))
    (try n w.Value with :? System.DivideByZeroException as e -> p "zero")
    (try n w.Value with :? System.DivideByZeroException as e -> p "zero")
    let outer = lazy (x.Value + 1)
    kind outer
    kind outer
"#,
        "made ev invalid bad invalid bad false ev 2 two 2 two failure three failure three ev ev zero zero invalid bad invalid bad \n",
    );
}

#[test]
fn adr0298_i4_nested_values_are_forced_one_by_one() {
    assert_prints(
        r#"let run () =
    let x = lazy (p "outer"; lazy (ev 1))
    let inner = x.Force()
    p "forced"
    b inner.IsValueCreated
    n (inner.Force())
    let y = lazy (p "outer"; lazy (ev 2))
    match y with Lazy _ -> p "matched"
    match y with Lazy (Lazy k) -> n k
"#,
        "outer forced false ev 1 outer matched ev 2 \n",
    );
}

#[test]
fn adr0298_i5_a_value_that_needs_itself_stops_the_program() {
    let mods = compile(
        "
let run () =
    let r = ref (lazy 0)
    r.Value <- lazy (r.Value.Force() + 1)
    p \"made\"
    n (r.Value.Force())
",
    );
    const MESSAGE: &str =
        "fsharp: a lazy value needs its own value (System.InvalidOperationException)";
    let [wasm, native] = outputs_wasm_and_native(&mods);
    for run in [&wasm, &native] {
        assert_eq!(String::from_utf8_lossy(&run.stdout), "made ");
        assert!(!run.status.success());
    }
    assert_eq!(native.status.code(), Some(70));
    let stderr = String::from_utf8_lossy(&native.stderr);
    assert_eq!(stderr, format!("{MESSAGE}\n"));
    assert_wasip1_fails(&mods, MESSAGE);
}

#[test]
fn adr0298_i6_unknown_lazy_forms_are_errors() {
    for (body, expected) in [
        (
            "Lazy<int>(fun () -> 1)",
            "Main.fs:7:12: unresolved name `Lazy`",
        ),
        (
            "new Lazy<int>(fun () -> 1)",
            "Main.fs:7:12: unresolved name `Lazy`",
        ),
        (
            "Lazy<int>.CreateFromValue 1",
            "Main.fs:7:12: unresolved name `Lazy.CreateFromValue`",
        ),
        ("(lazy 1).Result", "Main.fs:7:21: unresolved name `Result`"),
        ("Lazy 1", "Main.fs:7:12: unresolved name `Lazy`"),
        (
            "match lazy 1 with Lazy -> 1",
            "Main.fs:7:30: unsupported pattern `Lazy`",
        ),
        (
            "let rec x: Lazy<int> = lazy (x.Value + 1) in x",
            "Main.fs:7:20: unsupported declaration `Binding`",
        ),
        (
            "string (lazy 1)",
            "Main.fs:7:12: unsupported `string` of the type `Lazy int`",
        ),
        (
            "sprintf \"%A\" (lazy 1)",
            "Main.fs:7:12: unsupported `%A` of the type `Lazy int`",
        ),
        (
            "fun l -> l.Force()",
            "Main.fs:7:23: unresolved name `Force`",
        ),
    ] {
        let error = try_compile(&format!("let f () = {body}\nlet run () = ()\n")).expect_err(body);
        assert_eq!(error, expected, "{body}");
    }
}

/// `A3`: a list of a million items, computed as it is read.
#[test]
fn adr0298_a3_a_long_lazy_list_is_read_to_its_end() {
    assert_prints(
        r#"
let rec from k = { V = k; Next = lazy (from (k + 1)) }
let rec sum (c: Cell) k acc = if k = 0 then acc else sum (c.Next.Force()) (k - 1) (acc + c.V % 7)
let run () = n (sum (from 0) 1000000 0)
"#,
        "2999997 \n",
    );
}
