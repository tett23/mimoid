use mimoid_lang_common::cli::{compile_program, run_program_compiler_cli_with_exports};
use mimoid_ocaml::files::export_functions;
use mimoid_ocaml::lower::FRONTEND;

fn main() {
    run_program_compiler_cli_with_exports(
        "ocaml",
        |sources, exports| {
            let mut mods = compile_program(&FRONTEND, sources)?;
            export_functions(sources, &mut mods, exports)?;
            Ok(mods)
        },
        FRONTEND.dump_cst,
    );
}
