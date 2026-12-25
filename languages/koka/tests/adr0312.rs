//! ADR 0312: `parse-int` reads the integers that Koka 3.2.9 reads.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_without_and_with_optimization;
use std::path::Path;

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    compile_program(&FRONTEND, &[(Path::new("main.kk"), source)])
}

fn assert_prints(source: &str, expected: &str) {
    let mods = compile(source).expect("compile");
    assert_e2e_without_and_with_optimization(&mods, expected);
}

#[test]
fn adr0312_i4_parse_int_reads_the_format_of_koka() {
    assert_prints(
        r#"fun p(s : string, hex : bool = False) : console ()
  println(match s.parse-int(hex) { Just(n) -> n.show; Nothing -> "Nothing" })

fun main()
  p("12")
  p("-7")
  p("+5")
  p("")
  p(" 1")
  p("1 ")
  p("1_000")
  p("1__0")
  p("1_")
  p("0x1F")
  p("-0Xff_ff")
  p("0x")
  p("ff", True)
  p("-0x10", True)
  p("fg", True)
  p("123456789012345678901234567890")
  p("-0xffffffffffffffffffff")
  p("1.0")
  p("1.5")
  p("1.50e1")
  p("1.05e2")
  p("1.05e1")
  p("-2e3")
  p("1e+2")
  p("1e+")
  p("1e")
  p("1e-1")
  p("1.")
  p("0.0")
  p("1.2_5e2")
  p("9223372036854775808")
  p("-")
  p("abc")
  println("42".parse-int.default(0) + 1)
"#,
        "12\n-7\n5\nNothing\nNothing\nNothing\n1000\nNothing\nNothing\n31\n-65535\nNothing\n255\n-16\nNothing\n123456789012345678901234567890\n-1208925819614629174706175\n1\nNothing\n15\n105\nNothing\n-2000\n100\n1\nNothing\nNothing\nNothing\n0\n125\n9223372036854775808\nNothing\nNothing\n43\n",
    );
}
