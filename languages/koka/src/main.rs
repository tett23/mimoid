use mimoid_koka::lower::{FRONTEND, frontend_for_reference};
use mimoid_lang_common::cli::{
    CLink, LanguageFlags, ModuleFrontend, compile_program, run_program_compiler_cli_with_flags,
};

const PROFILE_FLAG: &str = "--koka-syntax-profile";

struct Options {
    frontend: ModuleFrontend,
    has_profile: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            frontend: FRONTEND,
            has_profile: false,
        }
    }
}

fn main() {
    run_program_compiler_cli_with_flags(
        "koka",
        &LanguageFlags {
            help: "  --koka-syntax-profile <reference-version>  require a verified Koka syntax profile",
            parse: |options: &mut Options, args| {
                if args[0] != PROFILE_FLAG {
                    return Ok(0);
                }
                let version = args
                    .get(1)
                    .filter(|version| !version.starts_with('-'))
                    .ok_or_else(|| format!("{PROFILE_FLAG} requires a reference version"))?;
                if options.has_profile {
                    return Err(format!("{PROFILE_FLAG} may only be specified once"));
                }
                options.frontend = frontend_for_reference(version)?;
                options.has_profile = true;
                Ok(2)
            },
            set_target: |_, _| (),
        },
        |inputs, _, options| {
            Ok((
                compile_program(&options.frontend, inputs)?,
                CLink::default(),
            ))
        },
        |source, options| (options.frontend.dump_cst)(source),
    );
}
