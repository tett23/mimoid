//! Checks Lean proofs about an mCore program without compiling it, and records of runs against TLA+
//! specifications (root ADR 0471).

use mimoid_ir::frontend_ir::{FrontendCoreModule, parse_frontend_core_binary};
use mimoid_proof::{ProofList, ProofMode, check_proofs, check_trace, lean_files};
use std::fs;
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "\
usage: mimoid-proof <command>

commands:
  names <in.mcor>                                list the functions of the program
  export <in.mcor> --proofs <file> --out <dir>   write the Lean files of the program
  check <in.mcor> --proofs <file> [--proof-check <changed|full>]
                                                 check the proofs without building
  trace <spec.tla> --config <file> <log>         check that a recorded run follows the
                                                 specification
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("mimoid-proof: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[&str]) -> Result<(), String> {
    let (proofs, out) = match args {
        ["names", input] => {
            // A reader such as `head` can stop early.
            use std::io::Write;
            let names: String = (read(input)?.funcs.iter())
                .map(|f| format!("{}\n", f.name))
                .collect();
            let _ = std::io::stdout().write_all(names.as_bytes());
            return Ok(());
        }
        ["trace", args @ ..] => {
            let [spec, "--config", config, log] = args else {
                return Err(format!("wrong arguments\n{USAGE}"));
            };
            let [spec, config, log] = [spec, config, log].map(Path::new);
            eprintln!(
                "{}",
                check_trace(spec, config, log).map_err(|e| e.to_string())?
            );
            return Ok(());
        }
        ["export" | "check", _, flags @ ..] => {
            let allowed: &[&str] = match args[0] {
                "export" => &["--proofs", "--out"],
                _ => &["--proofs", "--proof-check"],
            };
            let mut values: [Option<&str>; 2] = [None; 2];
            for flag in flags.chunks(2) {
                let [name, value] = flag else {
                    return Err(format!("missing value after {}", flag[0]));
                };
                let place = (allowed.iter().position(|a| a == name))
                    .ok_or_else(|| format!("unknown option '{name}'"))?;
                values[place] = Some(value);
            }
            (values[0].ok_or("missing --proofs <file>")?, values[1])
        }
        _ => return Err(format!("wrong arguments\n{USAGE}")),
    };
    let module = read(args[1])?;
    let text = |e: mimoid_proof::ProofError| e.to_string();
    let list = ProofList::read(Path::new(proofs)).map_err(text)?;
    if args[0] == "export" {
        let out = Path::new(out.ok_or("missing --out <dir>")?);
        for (path, lean) in lean_files(&module, &list).map_err(text)? {
            let path = out.join(path);
            path.parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::write(&path, lean))
                .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        }
        return Ok(());
    }
    let mode = match out.map(|name| (name, ProofMode::from_name(name))) {
        None => ProofMode::Changed,
        Some((_, Some(mode @ (ProofMode::Changed | ProofMode::Full)))) => mode,
        Some((name, _)) => return Err(format!("unknown --proof-check '{name}'")),
    };
    let table = check_proofs(&module, &list, mode).map_err(text)?;
    eprintln!("{}", table.report());
    Ok(())
}

fn read(path: &str) -> Result<FrontendCoreModule, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
    let module = parse_frontend_core_binary(&bytes).map_err(|e| format!("{path}: {e}"))?;
    module.validate().map_err(|e| format!("{path}: {e}"))?;
    Ok(module)
}
