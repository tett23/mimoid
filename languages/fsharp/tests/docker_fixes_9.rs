//! E2E tests for F# `.fsproj` cluster fixes:
//! - `System.Collections.Generic.IDictionary<'K, 'V>` subtyping, `:>`/`:?>`, `TryGetValue`/members,
//!   type extensions (`type IDictionary<'K, 'V> with`), and `Operators.lock`
//! - Delimited `;`-separated blocks in `[ ... ]`, `[| ... |]`, and `( ... )` when an item after `;`
//!   starts left of the first item (e.g. `[[0; 1];\n [2; 3]]`)

use mimoid_fsharp::lower::{FRONTEND, parse};
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(source: &str, expected: &str) {
    let modules = compile_program(&FRONTEND, &[(Path::new("Main.fs"), source)]).expect("compile");
    assert_e2e_wasm_and_native(&modules, expected);
}

#[test]
fn idictionary_try_get_value_lock_and_memoize() {
    assert_prints(
        r#"module Main

open System.Collections.Generic

let memoizeWith (memo:IDictionary<'a,'b>) (f: 'a -> 'b) =
    fun n ->
        lock memo
            (fun _ ->
                match memo.TryGetValue n with
                | true, res -> res
                | _ ->
                    let res = f n
                    memo.Add(n, res)
                    res)

let memoize f =
    let t = new Dictionary<_,_>()
    memoizeWith t f

type IDictionary<'b,'a> with
    member dict.TryLookup key =
        match dict.TryGetValue key with
        | true, v -> Some v
        | false, _ -> None

[<EntryPoint>]
let main _ =
    let calls = ref 0
    let square = memoize (fun x ->
        calls.Value <- calls.Value + 1
        x * x)
    let a = square 4
    let b = square 4
    let c = square 5
    printfn "%d:%d:%d:%d" a b c calls.Value

    let d = Dictionary<string, int>()
    d.Add("k1", 10)
    d.Add("k2", 20)
    let idict : IDictionary<string, int> = d :> IDictionary<_,_>
    let ok1, v1 = idict.TryGetValue "k1"
    let ok3, v3 = idict.TryGetValue("k3")
    let look1 = match idict.TryLookup "k1" with Some x -> x | None -> -1
    let look3 = match d.TryLookup "k3" with Some x -> x | None -> -1
    let hadK2 = idict.ContainsKey("k2")
    let rmK2 = idict.Remove("k2")
    let back : Dictionary<string, int> = idict :?> Dictionary<_,_>
    printfn "%b:%d %b:%d %d:%d %b:%b %d:%d"
        ok1 v1 ok3 v3 look1 look3 hadK2 rmK2 idict.["k1"] back.Count
    idict.Clear()
    printfn "cleared=%d" back.Count
    0
"#,
        "16:16:25:2\ntrue:10 false:0 10:-1 true:true 10:1\ncleared=0\n",
    );
}

#[test]
fn delimited_blocks_allow_semicolon_items_left_of_first_item() {
    assert_prints(
        r#"module Main

let sumRows (rows: int list list) =
    rows |> List.sumBy List.sum

[<EntryPoint>]
let main _ =
    let matrix = [[0; 1; 2];
                 [3; 4; 5];
                 [6; 7; 8]]
    let arr = [| 10;
               20;
               30 |]
    let x = (
        1;
      2 + 3
    )
    printfn "%d %d %d" (sumRows matrix) (Array.sum arr) x
    0
"#,
        "36 60 5\n",
    );
}

#[test]
fn undelimited_block_after_semicolon_still_respects_offside() {
    assert!(parse("module M\nlet m = [[0; 1];\n [2; 3]]\n").is_ok());
    let dedented = "module M\nlet f () =\n    let x =\n        1;\n  2\n    x\n";
    assert!(
        parse(dedented).is_err(),
        "undelimited ';' sequence item left of block column must still be rejected"
    );
}

#[test]
fn array_forall2_and_tuple_pipes() {
    assert_prints(
        r#"module Main

let show name f =
    try printfn "%s: OK %b" name (f ())
    with :? System.ArgumentException as e ->
        printfn "%s: EXN %s" name e.Message

let allClose (relTol: float) (absTol: float) (a1: float[]) (a2: float[]) =
    if a1.Length <> a2.Length then false
    else (a1, a2) ||> Array.forall2 (fun a b -> abs (a - b) <= absTol + relTol * abs b)

[<EntryPoint>]
let main _ =
    show "empty" (fun () -> Array.forall2 (fun _ _ -> false) [||] [||])
    show "all_true" (fun () -> Array.forall2 (<) [| 1; 2; 3 |] [| 2; 3; 4 |])
    show "short_false" (fun () ->
        let mutable count = 0
        let ok =
            Array.forall2
                (fun a b ->
                    count <- count + 1
                    a = b)
                [| 10; 20; 30 |]
                [| 10; 99; 30 |]
        printfn "short_count=%d" count
        ok)
    show "false_before_mismatch" (fun () -> Array.forall2 (<) [| 5; 6 |] [| 2 |])
    show "shorter_right" (fun () -> Array.forall2 (=) [| 1; 2 |] [| 1 |])
    show "shorter_left" (fun () -> Array.forall2 (=) [| 1 |] [| 1; 2; 3 |])
    printfn "allClose=%b:%b"
        (allClose 1e-5 1e-8 [| 1.0; -2.0 |] [| 1.0; -2.0 |])
        (allClose 1e-5 1e-8 [| 1.0; 2.0 |] [| 1.0; 2.1 |])
    printfn "pipe2=%d:%d"
        ((10, 3) ||> (-))
        (([| 1; 2 |], [| 2; 3 |]) ||> Array.forall2 (<) |> fun ok -> if ok then 1 else 0)
    0
"#,
        "empty: OK true\nall_true: OK true\nshort_count=2\nshort_false: OK false\nfalse_before_mismatch: EXN The arrays have different lengths.\narray1.Length = 2, array2.Length = 1 (Parameter 'array1')\nshorter_right: EXN The arrays have different lengths.\narray1.Length = 2, array2.Length = 1 (Parameter 'array1')\nshorter_left: EXN The arrays have different lengths.\narray1.Length = 1, array2.Length = 3 (Parameter 'array1')\nallClose=true:false\npipe2=7:1\n",
    );
}
