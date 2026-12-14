use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::run_module_compiler_cli;

fn main() {
    run_module_compiler_cli("idris2", &FRONTEND);
}
