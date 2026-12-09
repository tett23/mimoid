use mimoid_hs::lower::{compile_source, dump_cst};
use mimoid_lang_common::cli::run_compiler_cli;

fn main() {
    run_compiler_cli("haskell", compile_source, dump_cst);
}
