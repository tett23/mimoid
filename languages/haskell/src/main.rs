use mimoid_hs::lower::dump_cst;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::{SourceText, run_program_compiler_cli};

fn main() {
    run_program_compiler_cli("haskell", compile_program::<SourceText>, dump_cst);
}
