use mimoid_koka::lower::FRONTEND;
use mimoid_lang_common::cli::run_module_compiler_cli;

fn main() {
    run_module_compiler_cli("koka", &FRONTEND);
}
