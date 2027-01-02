use mimoid_fsharp::exports::export_functions;
use mimoid_fsharp::lower::{FRONTEND, dump_cst_with_options, preprocess_sources};
use mimoid_fsharp::preproc::{FSharpCompileOptions, is_valid_symbol};
use mimoid_lang_common::cli::{
    CLink, LanguageFlags, compile_program, run_program_compiler_cli_with_flags,
};

const FLAGS_HELP: &str = "  \
  -d:<symbol>, --define:<symbol>        define a conditional compilation symbol (repeatable;\n\
                                        also accepts -d <symbol> and --define <symbol>)\n";

fn insert_define(options: &mut FSharpCompileOptions, flag: &str, sym: &str) -> Result<(), String> {
    if !is_valid_symbol(sym) {
        return Err(format!("{flag} needs a symbol identifier, not '{sym}'"));
    }
    options.defines.insert(sym.to_owned());
    Ok(())
}

fn parse_fsharp_flag(options: &mut FSharpCompileOptions, args: &[String]) -> Result<usize, String> {
    let flag = args[0].as_str();
    if let Some(sym) = flag.strip_prefix("-d:") {
        insert_define(options, "-d:", sym)?;
        return Ok(1);
    }
    if let Some(sym) = flag.strip_prefix("--define:") {
        insert_define(options, "--define:", sym)?;
        return Ok(1);
    }
    if flag == "-d" || flag == "--define" {
        let sym = args
            .get(1)
            .ok_or_else(|| format!("missing symbol after {flag}"))?;
        insert_define(options, flag, sym)?;
        return Ok(2);
    }
    Ok(0)
}

fn main() {
    run_program_compiler_cli_with_flags(
        "fsharp",
        &LanguageFlags {
            help: FLAGS_HELP,
            parse: parse_fsharp_flag,
            set_target: |_, _| (),
        },
        |sources, exports, options| {
            let prepared = preprocess_sources(sources, options)?;
            let mut mods = compile_program(&FRONTEND, &prepared)?;
            export_functions(&prepared, &mut mods, exports)?;
            Ok((mods, CLink::default()))
        },
        dump_cst_with_options,
    );
}
