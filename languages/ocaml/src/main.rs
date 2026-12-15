use mimoid_lang_common::cli::run_module_compiler_cli;
use mimoid_ocaml::lower::FRONTEND;

fn main() {
    run_module_compiler_cli("ocaml", &FRONTEND);
}
