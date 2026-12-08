//! Native linker dispatch wrapper around `mold-macho` and `mold-elf`.

use std::ffi::OsString;

/// Supported native link targets for `mimoid-link`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeLinkTarget {
    Aarch64AppleDarwin,
    Aarch64UnknownLinuxGnu,
    X86_64UnknownLinuxGnu,
    X86_64UnknownLinuxMusl,
}

impl NativeLinkTarget {
    /// Parses a target triple string, rejecting `wasm32-*` and unknown targets.
    pub fn parse(triple: &str) -> Result<Self, String> {
        match triple {
            "aarch64-apple-darwin" => Ok(Self::Aarch64AppleDarwin),
            "aarch64-unknown-linux-gnu" => Ok(Self::Aarch64UnknownLinuxGnu),
            "x86_64-unknown-linux-gnu" => Ok(Self::X86_64UnknownLinuxGnu),
            "x86_64-unknown-linux-musl" => Ok(Self::X86_64UnknownLinuxMusl),
            t if t.starts_with("wasm32-") => Err(format!(
                "wasm32 target '{t}' is not supported by native linker"
            )),
            other => Err(format!("unsupported target triple '{other}'")),
        }
    }
}

/// Parsed CLI invocation ready to dispatch to `mold`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkInvocation {
    pub program: OsString,
    pub target: NativeLinkTarget,
    pub output: OsString,
    pub passthrough_args: Vec<OsString>,
}

/// Parses `mimoid-link` arguments (`argv` including `argv[0]`).
pub fn parse_cli_args(args: &[OsString]) -> Result<LinkInvocation, String> {
    let program = args
        .first()
        .cloned()
        .unwrap_or_else(|| OsString::from("mimoid-link"));
    let mut target: Option<NativeLinkTarget> = None;
    let mut output: Option<OsString> = None;
    let mut passthrough_args: Vec<OsString> = Vec::new();
    let mut has_input = false;

    let mut i = 1;
    while i < args.len() {
        let arg_lossy = args[i].to_string_lossy();
        match arg_lossy.as_ref() {
            "--target" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("missing value after --target".to_owned());
                };
                let val_str = val
                    .to_str()
                    .ok_or_else(|| "non-UTF-8 value after --target".to_owned())?;
                target = Some(NativeLinkTarget::parse(val_str)?);
            }
            "-o" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("missing value after -o".to_owned());
                };
                if val.is_empty() {
                    return Err("empty output path after -o".to_owned());
                }
                output = Some(val.clone());
            }
            "--linker-arg" => {
                i += 1;
                let Some(val) = args.get(i) else {
                    return Err("missing value after --linker-arg".to_owned());
                };
                passthrough_args.push(val.clone());
            }
            other => {
                if let Some(val) = other.strip_prefix("--target=") {
                    target = Some(NativeLinkTarget::parse(val)?);
                } else if let Some(val) = other.strip_prefix("--linker-arg=") {
                    passthrough_args.push(OsString::from(val));
                } else if other.starts_with('-') {
                    return Err(format!("unexpected argument '{other}'"));
                } else {
                    has_input = true;
                    passthrough_args.push(args[i].clone());
                }
            }
        }
        i += 1;
    }

    let target = target.ok_or_else(|| "missing required --target <triple>".to_owned())?;
    let output = output.ok_or_else(|| "missing required -o <output>".to_owned())?;
    if !has_input {
        return Err("missing input object or library files".to_owned());
    }

    Ok(LinkInvocation {
        program,
        target,
        output,
        passthrough_args,
    })
}

/// Builds the `argv` vector passed to `mold_macho::driver::main` or `mold_elf::driver::main`.
#[must_use]
pub fn build_mold_argv(inv: &LinkInvocation) -> Vec<OsString> {
    let mut mold_argv = Vec::with_capacity(inv.passthrough_args.len() + 6);
    mold_argv.push(inv.program.clone());
    match inv.target {
        NativeLinkTarget::Aarch64AppleDarwin => {
            mold_argv.push(OsString::from("-arch"));
            mold_argv.push(OsString::from("arm64"));
        }
        NativeLinkTarget::Aarch64UnknownLinuxGnu
        | NativeLinkTarget::X86_64UnknownLinuxGnu
        | NativeLinkTarget::X86_64UnknownLinuxMusl => {
            mold_argv.push(OsString::from("--no-fork"));
        }
    }
    mold_argv.push(OsString::from("-o"));
    mold_argv.push(inv.output.clone());
    mold_argv.extend(inv.passthrough_args.iter().cloned());
    mold_argv
}

/// Dispatches `mimoid-link` CLI arguments inside a dedicated single-link process.
/// Returns `2` on CLI argument errors prior to invoking `mold`, or `0` on success.
/// Note that `mold` itself terminates the process via `libc::_exit` on link failure.
pub fn run_cli(args: &[OsString]) -> i32 {
    let inv = match parse_cli_args(args) {
        Ok(inv) => inv,
        Err(err) => {
            eprintln!("mimoid-link: {err}");
            eprintln!(
                "usage: mimoid-link --target <triple> -o <output> <inputs...> [--linker-arg <arg>...]"
            );
            return 2;
        }
    };

    let mold_argv = build_mold_argv(&inv);
    match inv.target {
        NativeLinkTarget::Aarch64AppleDarwin => {
            // SAFETY: `mimoid-link` runs as a single-threaded process before `mold` spawns worker
            // threads; setting `MOLD_NO_FORK=1` prevents `mold_macho` from calling `fork_child()`.
            unsafe {
                std::env::set_var("MOLD_NO_FORK", "1");
            }
            let link = |arch: &str, parsed: mold_macho::driver::ParsedArgs| match arch {
                "arm64" => mold_macho_arm64::link(parsed),
                "x86_64" => mold_macho_x86_64::link(parsed),
                other => {
                    eprintln!("mimoid-link: unsupported Mach-O architecture '{other}'");
                    std::process::exit(2);
                }
            };
            mold_macho::driver::main(mold_argv, link);
        }
        NativeLinkTarget::Aarch64UnknownLinuxGnu => {
            let link = |arch: &str, cmdline: mold_elf::driver::Cmdline| -> Option<&'static str> {
                match arch {
                    "arm64" => mold_elf_arm64::link(cmdline),
                    "x86_64" => mold_elf_x86_64::link(cmdline),
                    other => {
                        eprintln!("mimoid-link: unsupported ELF architecture '{other}'");
                        std::process::exit(2);
                    }
                }
            };
            mold_elf::driver::main(mold_argv, "arm64", link);
        }
        NativeLinkTarget::X86_64UnknownLinuxGnu | NativeLinkTarget::X86_64UnknownLinuxMusl => {
            let link = |arch: &str, cmdline: mold_elf::driver::Cmdline| -> Option<&'static str> {
                match arch {
                    "arm64" => mold_elf_arm64::link(cmdline),
                    "x86_64" => mold_elf_x86_64::link(cmdline),
                    other => {
                        eprintln!("mimoid-link: unsupported ELF architecture '{other}'");
                        std::process::exit(2);
                    }
                }
            };
            mold_elf::driver::main(mold_argv, "x86_64", link);
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn os(items: &[&str]) -> Vec<OsString> {
        items.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_inputs_and_dash_prefixed_linker_args() {
        let args = os(&[
            "mimoid-link",
            "--target",
            "aarch64-apple-darwin",
            "-o",
            "out.bin",
            "a.o",
            "b.o",
            "--linker-arg",
            "-syslibroot",
            "--linker-arg",
            "/SDK",
            "--linker-arg=-lSystem",
        ]);
        let inv = parse_cli_args(&args).expect("parse should succeed");
        assert_eq!(inv.target, NativeLinkTarget::Aarch64AppleDarwin);
        assert_eq!(inv.output, OsString::from("out.bin"));
        assert_eq!(
            inv.passthrough_args,
            os(&["a.o", "b.o", "-syslibroot", "/SDK", "-lSystem"])
        );
        let argv = build_mold_argv(&inv);
        assert_eq!(
            argv,
            os(&[
                "mimoid-link",
                "-arch",
                "arm64",
                "-o",
                "out.bin",
                "a.o",
                "b.o",
                "-syslibroot",
                "/SDK",
                "-lSystem",
            ])
        );
    }

    #[test]
    fn elf_argv_includes_no_fork() {
        let args = os(&[
            "mimoid-link",
            "--target",
            "x86_64-unknown-linux-musl",
            "-o",
            "out.elf",
            "a.o",
            "--linker-arg",
            "--defsym=calloc=0",
        ]);
        let inv = parse_cli_args(&args).expect("parse should succeed");
        let argv = build_mold_argv(&inv);
        assert_eq!(
            argv,
            os(&[
                "mimoid-link",
                "--no-fork",
                "-o",
                "out.elf",
                "a.o",
                "--defsym=calloc=0",
            ])
        );
    }

    #[test]
    fn rejects_wasm_unknown_and_missing_required_args() {
        assert!(
            parse_cli_args(&os(&[
                "mimoid-link",
                "--target",
                "wasm32-unknown-unknown",
                "-o",
                "out",
                "a.o",
            ]))
            .is_err()
        );

        assert!(
            parse_cli_args(&os(&[
                "mimoid-link",
                "--target",
                "riscv64-unknown-linux-gnu",
                "-o",
                "out",
                "a.o",
            ]))
            .is_err()
        );

        assert!(
            parse_cli_args(&os(&[
                "mimoid-link",
                "--target",
                "x86_64-unknown-linux-musl",
                "a.o",
            ]))
            .is_err()
        );

        assert!(
            parse_cli_args(&os(&[
                "mimoid-link",
                "--target",
                "x86_64-unknown-linux-musl",
                "-o",
                "out",
            ]))
            .is_err()
        );

        assert!(
            parse_cli_args(&os(&[
                "mimoid-link",
                "--target",
                "x86_64-unknown-linux-musl",
                "-o",
                "out",
                "a.o",
                "--linker-arg",
            ]))
            .is_err()
        );
    }
}
