//! Root ADR 0281: names that were the same symbol before are different functions and
//! constructors.

use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn adr0281_i6_names_with_equal_old_symbols() {
    let src = r#"module Main

type T =
  | A' of int
  | A_u39_ of int

let x' (n: int) : int = n + 1
let x_u39_ (n: int) : int = n + 2

let value (t: T) : int =
  match t with
  | A' _ -> 1
  | A_u39_ _ -> 100

[<EntryPoint>]
let main _ =
  printfn "%d %d %d %d" (x' 1) (x_u39_ 1) (value (A' 0)) (value (A_u39_ 0))
  0
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("Main.fs"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "2 3 1 100\n");
}

/// The core names its own functions `f__1cps`, so a user function `cps` must stay an ordinary one.
#[test]
fn adr0281_i6_a_function_named_cps() {
    let src = r#"let rec cps (k : int list -> int) (xs : int list) : int =
    match xs with
    | [] -> k []
    | x :: r -> cps (fun a -> k (x :: a)) r
let hand (k : int list -> int) (xs : int list) : int = k (List.map (fun x -> x + 1) xs)
let rec loop (n : int) (f : (int list -> int) -> int list -> int) (g : (int list -> int) -> int list -> int) (acc : int) : int =
    if n = 0 then acc
    else loop (n - 1) g f (acc + f (fun a -> List.length a) [n; 2; 3])
[<EntryPoint>]
let main _ =
    printfn "%d" (loop 1000 cps hand 0)
    0
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("main.fs"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "3000\n");
}

/// The core makes `f__1cps` for the recursion of `f`, beside the `cps` of the module `f`.
#[test]
fn adr0281_i6_a_module_with_cps_beside_a_function() {
    let sources = [(
        Path::new("m.fs"),
        r#"module M
let rec g (n : int) : int = if n = 0 then 0 else 1 + g (n - 1) + (if n > 1000 then g (n - 2) else 0)
module g =
    let cps (n : int) : int = n * 2
[<EntryPoint>]
let main _ =
    printfn "%d" (g 100)
    printfn "%d" (g.cps 3)
    0
"#,
    )];
    let mods = compile_program(&FRONTEND, &sources).expect("compile");
    assert_e2e_wasm_and_native(&mods, "100\n6\n");
}
