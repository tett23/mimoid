use mimoid_lang_common::cli::run_module_compiler_cli;
use mimoid_scala3::lower::FRONTEND;

fn main() {
    run_module_compiler_cli("scala3", &FRONTEND);
}
