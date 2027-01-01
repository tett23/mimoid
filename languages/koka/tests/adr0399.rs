//! Constraints on locally inferred types introduced by `some`.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

#[test]
fn adr0399_i1_i2_i3_a1_selects_equality_after_some_constraints() {
    let source = r#"fun retains(x: a, ?a/(==): (a,a) -> bool, ?b/(==): (b,b) -> bool): alloc<global> (b -> <console,read<global>,write<global>> int)
  val rows: some<a,b> ref<global,list<(b,a)>> = ref([])
  fun create(arg: some<b> b)
    val found = (!rows).find(fn(r) ?b/(==)(r.fst, arg))
    rows := (!rows).filter(fn(r) !(r.fst == arg))
    rows := Cons((arg, x), !rows)
    found.is-just.show.println
    (!rows).length
  create
fun main()
  val create = retains("x", ?a/(==) = fn(x,y) False, ?b/(==) = fn(x,y) True)
  println(create(1))
  println(create(2))
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("main.kk"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "False\n1\nTrue\n1\n");
}

#[test]
fn adr0399_i1_i2_checks_annotation_scope() {
    let source = r#"fun main()
  val ints: some<a> list<a> = [42]
  val strings: some<a> list<a> = ["word"]
  println(ints.head.default(0))
  println(strings.head.default(""))
"#;
    let modules = compile_program(&FRONTEND, &[(Path::new("main.kk"), source)]).expect("compile");
    assert_e2e_without_and_with_optimization(&modules, "42\nword\n");

    let source = r#"fun main()
  val pair: some<a> (a,a) = (1, "word")
  println(pair.fst)
"#;
    let error = compile_program(&FRONTEND, &[(Path::new("main.kk"), source)])
        .expect_err("the pair has two incompatible fields");
    assert!(
        error.contains("main.kk:2:") && error.contains("type mismatch"),
        "{error}"
    );
}
