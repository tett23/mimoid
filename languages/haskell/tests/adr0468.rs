//! ADR 0468: `-i <dir>` source search path for `mimoid-hs`.

use mimoid::link_frontend_modules;
use mimoid_hs::extensions::HaskellExtensionScope;
use mimoid_hs::program::{
    HaskellCompileOptions, HaskellSubsetPolicy, compile_program_with_options,
};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "mimoid_adr0468_{tag}_{}_{}",
            std::process::id(),
            id
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create temp dir");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, rel: &str, contents: &str) -> PathBuf {
        let p = self.0.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).expect("create parent dirs");
        }
        std::fs::write(&p, contents).expect("write fixture");
        p
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn compile_with(
    files: &[(&str, &str)],
    options: &HaskellCompileOptions,
) -> Result<mimoid::frontend_ir::FrontendCoreModule, String> {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(path, text)| SourceText::utf8(*path, *text))
        .collect();
    let core = compile_program_with_options(&sources, options)?.core;
    Ok(link_frontend_modules(&[core]).expect("link"))
}

#[test]
fn adr0468_i1_without_include_dirs_preserves_unknown_module() {
    let main_src =
        "module Main where\nimport Text.Parsec.String\nmain :: IO ()\nmain = putStrLn \"ok\"\n";
    let err = compile_with(&[("Main.hs", main_src)], &HaskellCompileOptions::default())
        .expect_err("missing Text.Parsec.String must fail");
    assert!(err.contains("unknown module 'Text.Parsec.String'"), "{err}");

    let tmp = TempDir::new("i1");
    let main_path = tmp.write("Main.hs", main_src);
    let out_exe = tmp.path().join("out");
    let out = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .args([
            "-i",
            "",
            main_path.to_str().unwrap(),
            "-o",
            out_exe.to_str().unwrap(),
        ])
        .output()
        .expect("run mimoid-hs");
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("unknown module 'Text.Parsec.String'"),
        "{stderr}"
    );

    // StrictHaskell2010 does not reject `-i` / `include_dirs`.
    let strict_opts = HaskellCompileOptions {
        policy: HaskellSubsetPolicy::StrictHaskell2010,
        include_dirs: vec![tmp.path().to_path_buf()],
        ..HaskellCompileOptions::default()
    };
    let simple = [(
        "Main.hs",
        "module Main where\nmain :: IO ()\nmain = putStrLn \"strict\"\n",
    )];
    let mod_strict = compile_with(&simple, &strict_opts).expect("StrictHaskell2010 allows -i");
    let mod_plain = compile_with(&simple, &HaskellCompileOptions::default()).expect("plain");
    assert_eq!(mod_strict.to_binary_bytes(), mod_plain.to_binary_bytes());
}

#[test]
fn adr0468_i2_colon_and_repeated_order_resolves_transitive_imports() {
    let tmp = TempDir::new("i2");
    tmp.write(
        "d1/Foo/Bar.hs",
        "module Foo.Bar (barVal) where\nimport Foo.Baz (bazVal)\nimport Foo.Shared (sharedVal)\nbarVal :: Int\nbarVal = bazVal + sharedVal\n",
    );
    // d2/Foo/Bar.hs should be shadowed by d1/Foo/Bar.hs.
    tmp.write(
        "d2/Foo/Bar.hs",
        "module Foo.Bar (barVal) where\nbarVal :: Int\nbarVal = 999\n",
    );
    // Transitive import resolved from d2, and Foo.Shared reached via two paths (diamond).
    tmp.write(
        "d2/Foo/Baz.hs",
        "module Foo.Baz (bazVal) where\nimport Foo.Shared (sharedVal)\nbazVal :: Int\nbazVal = 30 + sharedVal\n",
    );
    tmp.write(
        "d2/Foo/Shared.hs",
        "module Foo.Shared (sharedVal) where\nsharedVal :: Int\nsharedVal = 6\n",
    );

    let main_src =
        "module Main where\nimport Foo.Bar (barVal)\nmain :: IO ()\nmain = print barVal\n";
    let opts = HaskellCompileOptions {
        include_dirs: vec![tmp.path().join("d1"), tmp.path().join("d2")],
        ..HaskellCompileOptions::default()
    };
    let module = compile_with(&[("Main.hs", main_src)], &opts).expect("compile transitive");
    assert_e2e_wasm_and_native(&[module], "42\n");

    // Module header mismatch must error rather than register under the wrong name.
    tmp.write(
        "d1/Foo/Mismatch.hs",
        "module Wrong.Name (x) where\nx :: Int\nx = 1\n",
    );
    let err = compile_with(
        &[(
            "Main.hs",
            "module Main where\nimport Foo.Mismatch (x)\nmain :: IO ()\nmain = print x\n",
        )],
        &opts,
    )
    .expect_err("module header mismatch must fail");
    assert!(
        err.contains("Wrong.Name") && err.contains("Foo.Mismatch"),
        "{err}"
    );

    // CLI: `-i d1:d2` and concatenated `-id1 -id2`.
    let main_path = tmp.write("app/Main.hs", main_src);
    let d1 = tmp.path().join("d1");
    let d2 = tmp.path().join("d2");
    let colon_arg = format!("{}:{}", d1.display(), d2.display());

    let exe1 = tmp.path().join("exe_colon");
    let build1 = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .args([
            "-i",
            &colon_arg,
            main_path.to_str().unwrap(),
            "-o",
            exe1.to_str().unwrap(),
        ])
        .output()
        .expect("run mimoid-hs colon");
    assert!(
        build1.status.success(),
        "colon build failed: {}",
        String::from_utf8_lossy(&build1.stderr)
    );
    let run1 = Command::new(&exe1).output().expect("run exe1");
    assert_eq!(String::from_utf8_lossy(&run1.stdout), "42\n");

    let exe2 = tmp.path().join("exe_concat");
    let flag1 = format!("-i{}", d1.display());
    let flag2 = format!("-i{}", d2.display());
    let build2 = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .args([
            &flag1,
            &flag2,
            main_path.to_str().unwrap(),
            "-o",
            exe2.to_str().unwrap(),
        ])
        .output()
        .expect("run mimoid-hs concat");
    assert!(
        build2.status.success(),
        "concat build failed: {}",
        String::from_utf8_lossy(&build2.stderr)
    );
    let run2 = Command::new(&exe2).output().expect("run exe2");
    assert_eq!(String::from_utf8_lossy(&run2.stdout), "42\n");
}

#[test]
fn adr0468_i3_explicit_inputs_and_base_library_precedence() {
    let tmp = TempDir::new("i3");
    // A Prelude.hs inside `-i` must NOT override BASE_LIBRARY Prelude.
    tmp.write(
        "d1/Prelude.hs",
        "module Prelude where\nthis is invalid syntax\n",
    );
    // A Custom.hs inside `-i` is shadowed by an explicit input module with the same name.
    tmp.write(
        "d1/Custom.hs",
        "module Custom (val) where\nval :: Int\nval = 100\n",
    );

    let main_src = "module Main where\nimport Custom (val)\nmain :: IO ()\nmain = print val\n";
    let explicit_custom = "module Custom (val) where\nval :: Int\nval = 7\n";
    let opts = HaskellCompileOptions {
        include_dirs: vec![tmp.path().join("d1")],
        ..HaskellCompileOptions::default()
    };
    let module = compile_with(
        &[("Main.hs", main_src), ("Custom.hs", explicit_custom)],
        &opts,
    )
    .expect("explicit input and BASE_LIBRARY win over -i");
    assert_e2e_wasm_and_native(&[module], "7\n");
}

#[test]
fn adr0468_i4_extensions_for_applies_to_included_sources() {
    let tmp = TempDir::new("i4");
    let d1 = tmp.path().join("d1");
    let d2 = tmp.path().join("d2");
    tmp.write(
        "d1/Foo/Case.hs",
        "module Foo.Case (pick) where\npick :: Maybe Int -> Int\npick = \\case\n  Just n -> n\n  Nothing -> 0\n",
    );
    tmp.write(
        "d2/Foo/Bonus.hs",
        "module Foo.Bonus (bonus) where\nbonus :: Int\n#ifdef FLAG_BONUS\nbonus = FLAG_BONUS\n#else\nbonus = 0\n#endif\n",
    );
    let main_src = "module Main where\nimport Foo.Case (pick)\nimport Foo.Bonus (bonus)\nmain :: IO ()\nmain = print (pick (Just (40 + bonus)), pick Nothing)\n";

    let opts = HaskellCompileOptions {
        include_dirs: vec![d1.clone(), d2.clone()],
        extensions: vec![
            HaskellExtensionScope {
                path: Some(d1.clone()),
                names: vec!["LambdaCase".to_owned()],
            },
            HaskellExtensionScope {
                path: None,
                names: vec!["CPP".to_owned()],
            },
        ],
        cpp_defines: vec![("FLAG_BONUS".to_owned(), "2".to_owned())],
        ..HaskellCompileOptions::default()
    };
    let module =
        compile_with(&[("Main.hs", main_src)], &opts).expect("extensions-for, -X, and -D work");
    assert_e2e_wasm_and_native(&[module], "(42,0)\n");

    // Reserved name check applies to `-i`-loaded files.
    tmp.write(
        "d1/Foo/Reserved.hs",
        "module Foo.Reserved (x) where\nprim'bad :: Int\nprim'bad = 1\nx :: Int\nx = prim'bad\n",
    );
    let err = compile_with(
        &[(
            "Main.hs",
            "module Main where\nimport Foo.Reserved (x)\nmain :: IO ()\nmain = print x\n",
        )],
        &opts,
    )
    .expect_err("reserved name in -i module must be rejected");
    assert!(err.contains("prim'bad"), "{err}");

    // CLI `--extensions-for <dir>=LambdaCase` + `-XCPP` + `-D` + `-i`.
    let main_path = tmp.write("Main.hs", main_src);
    let exe = tmp.path().join("exe");
    let ext_arg = format!("{}=LambdaCase", d1.display());
    let inc_arg = format!("{}:{}", d1.display(), d2.display());
    let build = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .args([
            "-i",
            &inc_arg,
            "--extensions-for",
            &ext_arg,
            "-XCPP",
            "-DFLAG_BONUS=2",
            main_path.to_str().unwrap(),
            "-o",
            exe.to_str().unwrap(),
        ])
        .output()
        .expect("run mimoid-hs with extensions-for");
    assert!(
        build.status.success(),
        "cli extensions-for failed: {}",
        String::from_utf8_lossy(&build.stderr)
    );
    let run = Command::new(&exe).output().expect("run exe");
    assert_eq!(String::from_utf8_lossy(&run.stdout), "(42,0)\n");
}

#[test]
fn adr0468_i1_cli_help_and_missing_arg() {
    let help = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .arg("--help")
        .output()
        .expect("run --help");
    assert!(help.status.success());
    let stderr = String::from_utf8_lossy(&help.stderr);
    assert!(
        stderr.contains("-i <dir>")
            && stderr
                .contains("search this directory (':' separated, repeatable) for imported modules"),
        "{stderr}"
    );

    let missing_only = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .arg("-i")
        .output()
        .expect("run -i");
    assert!(!missing_only.status.success());
    let err1 = String::from_utf8_lossy(&missing_only.stderr);
    assert!(err1.contains("-i"), "{err1}");

    let tmp = TempDir::new("missing_arg");
    let main_path = tmp.write("Main.hs", "module Main where\nmain = putStrLn \"hi\"\n");
    let missing_tail = Command::new(env!("CARGO_BIN_EXE_mimoid-hs"))
        .args([main_path.to_str().unwrap(), "-i"])
        .output()
        .expect("run Main.hs -i");
    assert!(!missing_tail.status.success());
    let err2 = String::from_utf8_lossy(&missing_tail.stderr);
    assert!(err2.contains("-i"), "{err2}");
}
