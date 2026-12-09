use mimoid_lang_common::cli::run_compiler_cli;
use mimoid_scala3::lower::{compile_source, dump_cst};

fn main() {
    run_compiler_cli("scala3", compile_source, dump_cst);
}
