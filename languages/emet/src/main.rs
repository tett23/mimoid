use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use mimoid_emet::{EmetStdlibConfig, build_stdlib};

fn main() -> ExitCode {
    let mut lib_dir = PathBuf::from("languages/emet/lib");
    let mut out_dir = env::temp_dir().join("mimoid-emet-stdlib");
    let mut format = String::from("mcor");
    let mut use_stdlib_flag = true;
    let mut strict = false;

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--lib-dir" => {
                let Some(val) = args.next() else {
                    eprintln!("error: --lib-dir requires a path");
                    return ExitCode::from(2);
                };
                lib_dir = PathBuf::from(val);
            }
            "--out-dir" => {
                let Some(val) = args.next() else {
                    eprintln!("error: --out-dir requires a path");
                    return ExitCode::from(2);
                };
                out_dir = PathBuf::from(val);
            }
            "--format" => {
                let Some(val) = args.next() else {
                    eprintln!("error: --format requires a value");
                    return ExitCode::from(2);
                };
                format = val;
            }
            "--no-stdlib" => {
                use_stdlib_flag = false;
            }
            "--strict" => {
                strict = true;
            }
            "-h" | "--help" => {
                println!(
                    "Usage: mimoid-emet [--lib-dir PATH] [--out-dir PATH] [--format mcor|wasm|json] [--no-stdlib] [--strict]"
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("error: unknown argument `{other}`");
                return ExitCode::from(2);
            }
        }
    }

    let mut config = EmetStdlibConfig::from_env(lib_dir, out_dir);
    config.use_stdlib_flag = use_stdlib_flag;
    config.format = format;

    match build_stdlib(&config) {
        Ok(report) => {
            println!(
                "Emet stdlib build report: total={} passed={} failed={}",
                report.total, report.passed, report.failed
            );
            for item in report.results.iter().filter(|r| !r.succeeded) {
                let msg = item.diagnostic.as_deref().unwrap_or("unknown error");
                eprintln!("FAIL {}: {}", item.source_path.display(), msg);
            }
            if strict && report.failed > 0 {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(1)
        }
    }
}
