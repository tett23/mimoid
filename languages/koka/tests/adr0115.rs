//! ADR 0115: Koka stdlib 100% compilation and `adr0053_a2` `BoxInt` RC fix.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn compile_koka_sources(
    sources: &[(&str, &str)],
) -> Result<Vec<mimoid::frontend_ir::FrontendCoreModule>, String> {
    let paths: Vec<(&Path, &str)> = sources.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &paths)
}

fn assert_prints(inputs: &[(&str, &str)], expected: &str) {
    let mods = compile_koka_sources(inputs).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0115_i1_boxint_in_tuple_and_maybe_preserves_i64_min() {
    let main = r#"import std/num/int64

fun wrap-min() : (maybe<int64>, maybe<int64>)
  val b = (-9223372036854775807.int64) - 1.int64
  (Just(b), Just(42.int64))

fun main()
  match wrap-min()
    (Just(vb), Just(vc)) -> println(vb.show ++ " " ++ vc.show)
    _ -> println("none")
"#;
    assert_prints(&[("main.kk", main)], "-9223372036854775808 42\n");
}

#[test]
fn adr0115_i2_effectful_top_val_compiles_with_emit_obj() {
    let lib = r#"pub val counter : ref<global, int> = ref(0)

pub fun read-counter() : <read<global>,div> int
  !counter
"#;
    compile_koka_sources(&[("lib.kk", lib)]).expect("effectful top-level val without main");
}

#[test]
fn adr0115_i3_extern_and_struct_field_defaults_resolve() {
    let main = r#"extern my-add(x : int, y : int = 10) : int
  c "my_add"

struct pair-info
  first-name : string
  alias-name : string = first-name

fun main()
  val p = Pair-info("koka")
  println(p.alias-name)
  println(my-add(1, 2).show)
"#;
    // We only check that default symbols are generated and compile without undefined symbol errors.
    // Calling an unimplemented extern traps at runtime, so keep `my-add(1)` in an unused helper.
    let _ = compile_koka_sources(&[(
        "main.kk",
        r#"extern my-add(x : int, y : int = 10) : int
  c "my_add"

pub fun call-default(x : int) : int
  my-add(x)

struct pair-info
  first-name : string
  alias-name : string = first-name

fun main()
  val p = Pair-info("koka")
  println(p.alias-name)
"#,
    )])
    .expect("extern default and struct prior-field default");
    let _ = main;
    assert_prints(
        &[(
            "main2.kk",
            r#"struct pair-info
  first-name : string
  alias-name : string = first-name

fun main()
  val p = Pair-info("koka")
  println(p.alias-name)
"#,
        )],
        "koka\n",
    );
}

#[test]
fn adr0115_i4_negative_hex_int_and_hex_float_literals() {
    let main = r#"import std/num/int32
import std/num/float64

fun main()
  val a = -0x80000000
  val b = 0x1.0p54
  println(a.show)
  println(b.show)
"#;
    assert_prints(
        &[("main.kk", main)],
        "-2147483648\n1.8014398509481984e+16\n",
    );
}

#[test]
fn adr0115_i5_zero_arg_func_value_and_block_list_element() {
    let main = r#"fun zero() : int
  42

fun run-zero(f : () -> int) : int
  f()

fun run-first(fs : list<() -> int>) : int
  match fs
    Cons(f, _) -> f()
    Nil -> 0

fun main()
  println(run-zero(zero).show)
  println(run-first([{ 7 }, { 8 }]).show)
"#;
    assert_prints(&[("main.kk", main)], "42\n7\n");
}

#[test]
fn adr0115_i6_effect_op_types_propagate_to_method_and_lambda() {
    let main = r#"import std/num/int32

effect my-rng
  fun next-i32() : int32

fun take-sslice(f : sslice -> bool) : bool
  f("abc".slice)

effect my-parse
  fun my-satisfy(pred : sslice -> bool) : bool

fun test-ops() : <my-rng,my-parse> int
  val n = next-i32().int
  val ok = my-satisfy(fn(s) s.is-empty)
  if ok then n else n + 1

fun main()
  with fun next-i32() 41.int32
  with fun my-satisfy(p) take-sslice(p)
  println(test-ops().show)
"#;
    assert_prints(&[("main.kk", main)], "42\n");
}

#[test]
fn adr0115_i7_abstract_struct_pub_field_and_tuple5_accessor() {
    let lib = r#"module lib

abstract struct box-val (
  pub inner : int,
  secret : int
)

pub fun make-box(x : int) : box-val
  Box-val(x, 0)
"#;
    let main = r#"import lib

fun main()
  val b = make-box(10)
  val t = (1, 2, 3, 4, 5)
  println((b.inner + t.fst).show)
"#;
    assert_prints(&[("main.kk", main), ("lib.kk", lib)], "11\n");
}

#[test]
fn adr0115_i8_logical_or_overload_and_bool_fallback() {
    let main = r#"fun main()
  val s = "" || "UTC"
  val b = True || False
  println(s)
  println(b.show)
"#;
    assert_prints(&[("main.kk", main)], "UTC\nTrue\n");
}
