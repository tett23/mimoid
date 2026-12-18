use mimoid_hs::lower::{dump_cst, dump_cst_with_path};
use mimoid_hs::program::compile_program_with_exports;
use mimoid_lang_common::cli::{SourceText, run_program_compiler_cli_with_exports};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--dump-cst")
        && args
            .iter()
            .all(|a| a == "--dump-cst" || !a.starts_with('-'))
    {
        let paths: Vec<&str> = args
            .iter()
            .filter(|a| *a != "--dump-cst")
            .map(String::as_str)
            .collect();
        if !paths.is_empty() {
            for p in paths {
                let path = Path::new(p);
                match SourceText::read(path)
                    .and_then(|src| dump_cst_with_path(&src.text, Some(&src.path)))
                {
                    Ok(cst) => {
                        println!("=== CST {p} ===");
                        print!("{cst}");
                    }
                    Err(e) => {
                        eprintln!("haskell: {e}");
                        std::process::exit(1);
                    }
                }
            }
            return;
        }
    }
    run_program_compiler_cli_with_exports(
        "haskell",
        compile_program_with_exports::<SourceText>,
        dump_cst,
    );
}
