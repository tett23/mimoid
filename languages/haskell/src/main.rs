use mimoid_hs::extensions::{HaskellExtensionScope, prepare_source};
use mimoid_hs::lower::{dump_cst_preprocessed, dump_cst_with_path};
use mimoid_hs::program::{HaskellCompileOptions, compile_program_with_exports_and_options};
use mimoid_lang_common::cli::{LanguageFlags, SourceText, run_program_compiler_cli_with_flags};
use std::path::{Path, PathBuf};

const FLAGS_HELP: &str = "  \
  -X<extension>                         turn a GHC extension on (-XNo... turns it off) in every input
  --extensions-for <path>=<ext>[,...]   use these extensions for the inputs under <path> instead of -X
  -D<name>[=<value>]                    define a CPP name (1 without a value) in every input
";

/// Reads `-X`, `--extensions-for` and `-D` (ADR 0189).
fn parse_flag(options: &mut HaskellCompileOptions, args: &[String]) -> Result<usize, String> {
    let flag = args[0].as_str();
    if flag == "--extensions-for" {
        let value = args
            .get(1)
            .ok_or("missing <path>=<ext>[,...] after --extensions-for")?;
        // The names have no `=`, so a path may have one.
        let (path, names) = value
            .rsplit_once('=')
            .filter(|(path, _)| !path.is_empty())
            .ok_or_else(|| format!("--extensions-for needs <path>=<ext>[,...], not '{value}'"))?;
        options.extensions.push(HaskellExtensionScope {
            path: Some(PathBuf::from(path)),
            names: names
                .split(',')
                .filter(|n| !n.is_empty())
                .map(str::to_owned)
                .collect(),
        });
        return Ok(2);
    }
    if let Some(name) = flag.strip_prefix("-X") {
        if name.is_empty() {
            return Err("missing extension name after -X".to_owned());
        }
        match options.extensions.iter_mut().find(|s| s.path.is_none()) {
            Some(scope) => scope.names.push(name.to_owned()),
            None => options.extensions.push(HaskellExtensionScope {
                path: None,
                names: vec![name.to_owned()],
            }),
        }
        return Ok(1);
    }
    if let Some(define) = flag.strip_prefix("-D") {
        let (name, value) = define.split_once('=').unwrap_or((define, "1"));
        if name.is_empty()
            || name.starts_with(|c: char| c.is_ascii_digit())
            || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(format!("-D needs a CPP name, not '{name}'"));
        }
        options
            .cpp_defines
            .push((name.to_owned(), value.to_owned()));
        return Ok(1);
    }
    Ok(0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--dump-cst")
        && args
            .iter()
            .all(|a| a == "--dump-cst" || !a.starts_with('-'))
    {
        let paths: Vec<&str> = args
            .iter()
            .filter(|a| *a != "--dump-cst")
            .map(String::as_str)
            .collect();
        if !paths.is_empty() {
            for p in paths {
                let path = Path::new(p);
                match SourceText::read(path)
                    .and_then(|src| dump_cst_with_path(&src.text, Some(&src.path)))
                {
                    Ok(cst) => {
                        println!("=== CST {p} ===");
                        print!("{cst}");
                    }
                    Err(e) => {
                        eprintln!("haskell: {e}");
                        std::process::exit(1);
                    }
                }
            }
            return;
        }
    }
    run_program_compiler_cli_with_flags(
        "haskell",
        &LanguageFlags {
            help: FLAGS_HELP,
            parse: parse_flag,
        },
        |sources, exports, options| {
            compile_program_with_exports_and_options(sources, exports, options)
        },
        |text, options| {
            let source = SourceText::utf8("", text);
            let prepared = prepare_source(&source, &options.extensions, &options.cpp_defines)?;
            dump_cst_preprocessed(&prepared.text)
        },
    );
}
