use mimoid_fsharp::exports::export_functions;
use mimoid_fsharp::lower::FRONTEND;
use mimoid_lang_common::cli::{compile_program, run_program_compiler_cli_with_exports};

fn main() {
    run_program_compiler_cli_with_exports(
        "fsharp",
        |sources, exports| {
            let mut mods = compile_program(&FRONTEND, sources)?;
            export_functions(sources, &mut mods, exports)?;
            Ok(mods)
        },
        FRONTEND.dump_cst,
    );
}
