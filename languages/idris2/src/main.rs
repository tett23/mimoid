use mimoid_idris2::lower::{compile_source, dump_cst};
use mimoid_lang_common::cli::run_compiler_cli;

fn main() {
    run_compiler_cli("idris2", compile_source, dump_cst);
}
