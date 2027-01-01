use mimoid_lang_common::cli::{
    CLink, LanguageFlags, compile_program, run_program_compiler_cli_with_flags,
};
use mimoid_ocaml::dune_modules::DuneModules;
use mimoid_ocaml::files::export_functions;
use mimoid_ocaml::lower::FRONTEND;
use std::path::PathBuf;

#[derive(Default)]
struct Options {
    dune_module_map: Option<PathBuf>,
}

fn main() {
    let flags = LanguageFlags {
        help: "  --dune-module-map FILE  Compile the fixed Dune module map rooted at FILE's directory",
        parse: |options: &mut Options, args| {
            if args.first().is_none_or(|flag| flag != "--dune-module-map") {
                return Ok(0);
            }
            let Some(path) = args.get(1) else {
                return Err("--dune-module-map requires a file".to_owned());
            };
            if options.dune_module_map.replace(path.into()).is_some() {
                return Err("--dune-module-map may be supplied once".to_owned());
            }
            Ok(2)
        },
        set_target: |_, _| (),
    };
    run_program_compiler_cli_with_flags(
        "ocaml",
        &flags,
        |sources, exports, options| {
            if let Some(map) = &options.dune_module_map {
                let absolute = map
                    .canonicalize()
                    .map_err(|e| format!("{}: {e}", map.display()))?;
                let root = absolute
                    .parent()
                    .ok_or_else(|| "Dune module map has no parent directory".to_owned())?;
                let text = std::fs::read_to_string(&absolute)
                    .map_err(|e| format!("{}: {e}", map.display()))?;
                let layout = DuneModules::parse(&text)?;
                let mut inputs = sources.to_vec();
                for src in &mut inputs {
                    src.path = src
                        .path
                        .canonicalize()
                        .map_err(|e| format!("{}: {e}", src.path.display()))?;
                }
                return Ok((layout.compile(root, &inputs, exports)?, CLink::default()));
            }
            let mut mods = compile_program(&FRONTEND, sources)?;
            export_functions(sources, &mut mods, exports)?;
            Ok((mods, CLink::default()))
        },
        |source, _| (FRONTEND.dump_cst)(source),
    );
}
