use mimoid_lang_common::cli::run_compiler_cli;
use mimoid_ocaml::lower::{compile_source, dump_cst};

fn main() {
    run_compiler_cli("ocaml", compile_source, dump_cst);
}
