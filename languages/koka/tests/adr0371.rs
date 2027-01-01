use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use std::path::Path;
use std::process::Command;

#[test]
fn adr0371_i1_explicit_profile_rejects_unverified_reference_before_parsing() {
    let output = Command::new(env!("CARGO_BIN_EXE_mimoid-koka"))
        .args([
            "--koka-syntax-profile",
            "3.1.2",
            "this-source-does-not-exist.kk",
            "--dump-cst",
        ])
        .output()
        .expect("run mimoid-koka");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        "koka: no verified Koka syntax profile for reference version `3.1.2`\n"
    );
}

#[test]
fn adr0371_i1_default_keeps_adr0327_hole_spelling() {
    let path = Path::new("main.kk");
    let source = "fun main()\n  val c = ctx Cons(1, _)\n  println((c ++. Nil).show)\n";
    let error = compile_program(&FRONTEND, &[(path, source)]).expect_err("reject underscore");
    assert_eq!(error, "main.kk:2:23: unsupported expression `Atom`");

    let source = "fun main()\n  val c = ctx Cons(1, hole)\n  println((c ++. Nil).show)\n";
    compile_program(&FRONTEND, &[(path, source)]).expect("compile the default hole syntax");
}

#[test]
fn adr0371_i2_context_hole_forms() {
    let source = r#"fun mark(n: int) : console int
  println("init")
  n
fun main()
  val identity = ctx _
  println((identity ++. 42).show)
  val c = ctx Cons(mark(1), _)
  println((c ++. [2]).show)
  println((c ++. [3]).show)
"#;
    let frontend = mimoid_koka::lower::frontend_for_reference("3.1.3").expect("verified reference");
    let modules = compile_program(&frontend, &[(Path::new("main.kk"), source)]).expect("compile");
    mimoid_lang_common::harness::assert_e2e_without_and_with_optimization(
        &modules,
        "42\ninit\n[1,2]\n[1,3]\n",
    );
}

#[test]
fn adr0371_i2_context_wildcard_scope_and_hole_count() {
    let frontend = mimoid_koka::lower::frontend_for_reference("3.1.3").expect("verified reference");
    let path = Path::new("main.kk");
    let outside = "fun main()\n  println(_)\n";
    let error = compile_program(&frontend, &[(path, outside)]).expect_err("reject outside ctx");
    assert!(error.contains("unsupported expression"), "{error}");

    let twice = "fun main()\n  val c = ctx Cons(_, _)\n  println(0)\n";
    let error = compile_program(&frontend, &[(path, twice)]).expect_err("reject two holes");
    assert!(error.contains("needs exactly one `hole`"), "{error}");
}
