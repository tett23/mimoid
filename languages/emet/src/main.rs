use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use mimoid_emet::{EmetStdlibConfig, build_stdlib, default_jobs, parse_emit_spec, validate_target};

struct CliOptions {
    lib_dir: PathBuf,
    out_dir: PathBuf,
    format: String,
    target: Option<String>,
    jobs: usize,
    use_stdlib_flag: bool,
    strict: bool,
    help: bool,
}

fn parse_cli_args<I>(args: I) -> Result<CliOptions, String>
where
    I: IntoIterator<Item = String>,
{
    let mut opts = CliOptions {
        lib_dir: PathBuf::from("languages/emet/lib"),
        out_dir: env::temp_dir().join("mimoid-emet-stdlib"),
        format: String::from("mcor"),
        target: None,
        jobs: default_jobs(),
        use_stdlib_flag: true,
        strict: false,
        help: false,
    };

    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--lib-dir" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--lib-dir requires a path".to_string())?;
                opts.lib_dir = PathBuf::from(val);
            }
            "--out-dir" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--out-dir requires a path".to_string())?;
                opts.out_dir = PathBuf::from(val);
            }
            "--format" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--format requires a value".to_string())?;
                parse_emit_spec(&val)?;
                opts.format = val;
            }
            "--emit" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--emit requires a value".to_string())?;
                parse_emit_spec(&val)?;
                opts.format = val;
            }
            "--target" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--target requires a triple".to_string())?;
                validate_target(&val)?;
                opts.target = Some(val);
            }
            "--jobs" => {
                let val = iter
                    .next()
                    .ok_or_else(|| "--jobs requires a positive integer".to_string())?;
                let parsed = val
                    .parse::<usize>()
                    .map_err(|_| format!("invalid --jobs value `{val}`"))?;
                if parsed == 0 {
                    return Err("--jobs must be at least 1".to_string());
                }
                opts.jobs = parsed;
            }
            "--no-stdlib" => {
                opts.use_stdlib_flag = false;
            }
            "--strict" => {
                opts.strict = true;
            }
            "-h" | "--help" => {
                opts.help = true;
                return Ok(opts);
            }
            other => {
                return Err(format!("unknown argument `{other}`"));
            }
        }
    }

    Ok(opts)
}

fn main() -> ExitCode {
    let opts = match parse_cli_args(env::args().skip(1)) {
        Ok(opts) => opts,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::from(2);
        }
    };

    if opts.help {
        println!(
            "Usage: mimoid-emet [--lib-dir PATH] [--out-dir PATH] [--format mcor|wasm|wasi|obj|staticlib|exe|json] [--emit KIND] [--target TRIPLE] [--jobs N] [--no-stdlib] [--strict]"
        );
        return ExitCode::SUCCESS;
    }

    let mut config = EmetStdlibConfig::from_env(opts.lib_dir, opts.out_dir);
    config.use_stdlib_flag = opts.use_stdlib_flag;
    config.format = opts.format;
    config.target = opts.target;
    config.jobs = opts.jobs;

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
            if opts.strict && report.failed > 0 {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_rejects_unknown_format_emit_and_target() {
        assert!(parse_cli_args(["--format", "unknown"].map(String::from)).is_err());
        assert!(parse_cli_args(["--emit", "unknown"].map(String::from)).is_err());
        assert!(parse_cli_args(["--target", "unknown-triple"].map(String::from)).is_err());
        assert!(parse_cli_args(["--jobs", "0"].map(String::from)).is_err());
    }

    #[test]
    fn cli_accepts_native_target_emit_and_jobs() {
        let opts = parse_cli_args(
            [
                "--emit",
                "obj",
                "--target",
                "aarch64-apple-darwin",
                "--jobs",
                "4",
            ]
            .map(String::from),
        )
        .expect("valid args");
        assert_eq!(opts.format, "obj");
        assert_eq!(opts.target.as_deref(), Some("aarch64-apple-darwin"));
        assert_eq!(opts.jobs, 4);
    }
}
