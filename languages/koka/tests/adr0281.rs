//! Root ADR 0281: names that were the same symbol before are different functions and
//! constructors.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

#[test]
fn adr0281_i6_names_with_equal_old_symbols() {
    let src = r#"fun a-b(n : int) : int
  n + 1

fun a_b(n : int) : int
  n + 2

fun a'(n : int) : int
  n + 3

fun a_u39_(n : int) : int
  n + 4

fun main() : console ()
  println(a-b(1).show ++ " " ++ a_b(1).show ++ " " ++ a'(1).show ++ " " ++ a_u39_(1).show)
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("k1.kk"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "2 3 4 5\n");
}

/// The core names its own functions `f__1cps`, so a user function `cps` must stay an ordinary one.
#[test]
fn adr0281_i6_a_function_named_cps() {
    let src = r#"fun cps(k : (list<int>) -> div int, xs : list<int>) : div int
  match xs
    Nil -> k([])
    Cons(x, r) -> cps(fn(a) k(Cons(x, a)), r)

fun hand(k : (list<int>) -> div int, xs : list<int>) : div int
  k(xs.map(fn(x) x + 1))

fun loop(n : int, fs : list<((list<int>) -> div int, list<int>) -> div int>, acc : int) : div int
  if n == 0 then acc
  else
    match fs
      Cons(f, Cons(g, _)) ->
        val h = if n % 2 == 0 then f else g
        loop(n - 1, fs, acc + h(fn(a) a.length, [n, 2, 3]))
      _ -> 0

fun main()
  println(loop(1000, [cps, hand], 0))
"#;
    let mods = compile_program(&FRONTEND, &[(Path::new("main.kk"), src)]).expect("compile");
    assert_e2e_wasm_and_native(&mods, "3000\n");
}

/// The core makes `f__1cps` for the recursion of `f`, beside the `cps` of the module `f`.
#[test]
fn adr0281_i6_a_module_with_cps_beside_a_function() {
    let sources = [
        (
            Path::new("main.kk"),
            r#"import a/f
import a

fun main()
  println(f(100) + cps(3))
"#,
        ),
        (
            Path::new("a.kk"),
            r#"module a

pub fun f(n : int) : div int
  if n == 0 then 0 else 1 + f(n - 1) + (if n > 1000 then f(n - 2) else 0)
"#,
        ),
        (
            Path::new("a/f.kk"),
            r#"module a/f

pub fun cps(n : int) : int
  n * 2
"#,
        ),
    ];
    let mods = compile_program(&FRONTEND, &sources).expect("compile");
    assert_e2e_wasm_and_native(&mods, "106\n");
}
