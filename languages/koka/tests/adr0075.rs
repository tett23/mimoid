//! ADR 0075: Koka short `module` headers and package-relative path resolution.
//! One test per row of the boundary table; runnable rows verify both native and Wasm.

use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::Path;

fn assert_prints(inputs: &[(&str, &str)], expected: &str) {
    let paths: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    let mods = compile_program(&FRONTEND, &paths).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

#[test]
fn adr0075_i1_short_module_header_resolves_package_relative_import() {
    let bytes = "module bytes\n\npub fun f() : int\n  42\n";
    let main = "module bytesb\nimport hlib/ext/bytes\n\nfun main()\n  println(f() + bytes/f() + hlib/ext/bytes/f())\n";
    assert_prints(
        &[("hlib/ds/bytesb.kk", main), ("hlib/ext/bytes.kk", bytes)],
        "126\n",
    );
}

#[test]
fn adr0075_i2_i3_same_short_header_in_different_dirs_chooses_closest() {
    let list1 = "module list\n\npub fun f() : int\n  1\n";
    let list2 = "module list\n\npub fun f() : int\n  2\n";
    let main = "import list\n\nfun main()\n  println(f())\n";
    assert_prints(
        &[
            ("pkg2/main.kk", main),
            ("pkg1/ext/list.kk", list1),
            ("pkg2/components/list.kk", list2),
        ],
        "2\n",
    );
}

#[test]
fn adr0075_i3_equidistant_duplicate_modules_fail_as_unknown() {
    let dup1 = "module dup\n\npub fun f() : int\n  1\n";
    let dup2 = "module dup\n\npub fun f() : int\n  2\n";
    let main = "import dup\n\nfun main()\n  println(1)\n";
    let err = compile_program(
        &FRONTEND,
        &[
            (Path::new("main.kk"), main),
            (Path::new("a/dup.kk"), dup1),
            (Path::new("b/dup.kk"), dup2),
        ],
    )
    .expect_err("equidistant duplicates must not be guessed");
    assert!(
        err.contains("unknown module `dup`"),
        "expected unknown module `dup`, got: {err}"
    );
}

#[test]
fn adr0075_i4_reexport_pub_import_with_short_module_header() {
    let ui = "module ui\n\npub fun v() : int\n  9\n";
    let pad = "module pad\npub import ui\n";
    let main = "import pkg/sub/pad\n\nfun main()\n  println(v())\n";
    assert_prints(
        &[
            ("main.kk", main),
            ("pkg/ui.kk", ui),
            ("pkg/sub/pad.kk", pad),
        ],
        "9\n",
    );
}

#[test]
fn adr0075_i5_stdlib_override_and_bare_filename_preserve_declared_path() {
    let custom = "module my/core/list\n\npub fun map-one(x : int) : int\n  x + 1\n";
    let std_list = "module std/core/list\n\npub fun take(xs : list<int>, n : int) : int\n  42\n";
    let main = "import my/core/list\nimport std/core/list\n\nfun main()\n  println(map-one(1) + [10].take(1))\n";
    let mods = compile_program(
        &FRONTEND,
        &[
            (Path::new("main.kk"), main),
            (Path::new("list.kk"), custom),
            (Path::new("/tmp/shadow/list.kk"), std_list),
        ],
    )
    .expect("compile program");
    assert!(
        mods[1]
            .funcs
            .iter()
            .any(|f| f.name == "my__core__list__0map_mnone"),
        "expected my__core__list__0map_mnone in {:?}",
        mods[1].funcs.iter().map(|f| &f.name).collect::<Vec<_>>()
    );
    assert_e2e_wasm_and_native(&mods, "44\n");
}
