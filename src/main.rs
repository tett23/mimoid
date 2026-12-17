use mimoid::frontend_ir::MCORE_BIN_MAGIC;
#[cfg(feature = "emet-frontend")]
use mimoid::json::{JsonValue, parse_json};
use mimoid::{
    CompileOptions, EmitKind, TailCallMode, TargetTriple, compile_mcore_binaries,
    compile_mcore_binary, link_mcore_binaries,
};
#[cfg(feature = "emet-frontend")]
use mimoid::{ast, compile_ast_cbor, compile_ast_json, compile_modules, emet};
#[cfg(feature = "emet-frontend")]
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, Read, Write};
#[cfg(feature = "emet-frontend")]
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{self, Command};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum LinkerMode {
    #[default]
    Internal,
    Mold,
}

impl LinkerMode {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "internal" => Ok(Self::Internal),
            "mold" => Ok(Self::Mold),
            _ => Err(format!("unsupported linker '{s}' (expected internal|mold)")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum InputFormat {
    #[default]
    Auto,
    Ast,
    AstCbor,
    McoreIr,
}

impl InputFormat {
    fn parse(s: &str) -> Result<Self, String> {
        match s {
            "auto" => Ok(Self::Auto),
            "ast" => Ok(Self::Ast),
            "ast-cbor" => Ok(Self::AstCbor),
            "mcore-ir" => Ok(Self::McoreIr),
            _ => Err(format!(
                "unsupported input format '{s}' (expected auto|ast|ast-cbor|mcore-ir)"
            )),
        }
    }
}

struct TempObjGuard {
    path: PathBuf,
}

impl Drop for TempObjGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn print_compile_help() -> ! {
    println!(
        "usage: mimoid compile <input|-> -o <out> [options]

Linker options:
  --linker <internal|mold>    Native linker backend (default: internal)
  --link-input <path>         Additional .o, .a, .so, .dylib, or .tbd input (repeatable)
  --gc-sections               Remove unreachable sections/subsections
  --no-gc-sections            Keep all input sections
  --icf <safe|none>           Identical code folding mode (default: none)
  -L <dir>                    Add library search directory (repeatable)
  -l <name>                   Link library by name (repeatable)"
    );
    process::exit(0);
}

fn print_usage_and_exit() -> ! {
    eprintln!(
        "usage:\n  mimoid compile <input|-> -o <out> [--input-format <auto|ast|ast-cbor|mcore-ir>] [--link-mcor <path>] [--target <triple>] [--emit <auto|exe|obj|staticlib|sharedlib>] [--linker <internal|mold>] [--link-input <path>] [-L <dir>] [-l <name>] [--gc-sections|--no-gc-sections] [--icf <safe|none>] [--link-arg <arg>] [--mimoid-link <path>] [--source <file.emet>] [--parser <emet-parse>] [--dump-mcore] [--dump-mssa] [--stats] [--profile] [--profile-json] [--no-tail-call] [--no-opt]\n  mimoid link <in1.mcor> [<in2.mcor> ...] -o <out.mcor|->\n  mimoid lower-emet <input|-> -o <out.mcore|-> [--input-format <ast|ast-cbor>] [--source <file.emet>] [--parser <emet-parse>]"
    );
    process::exit(2);
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() <= 1 {
        println!("mimoid {}", mimoid::version());
        return;
    }

    match args[1].as_str() {
        "compile" => run_compile(&args[2..]),
        "link" => run_link(&args[2..]),
        "lower-emet" => run_lower_emet(&args[2..]),
        _ => print_usage_and_exit(),
    }
}

fn read_input_bytes(in_path: &str) -> Vec<u8> {
    if in_path == "-" {
        let mut buf = Vec::new();
        if let Err(e) = io::stdin().read_to_end(&mut buf) {
            eprintln!("mimoid: failed to read stdin: {e}");
            process::exit(1);
        }
        buf
    } else {
        match fs::read(in_path) {
            Ok(bytes) => bytes,
            Err(e) => {
                eprintln!("mimoid: failed to read '{in_path}': {e}");
                process::exit(1);
            }
        }
    }
}

#[cfg(feature = "emet-frontend")]
fn with_cbor_input<T>(in_path: &str, decode: impl FnOnce(&mut dyn BufRead) -> T) -> T {
    if in_path == "-" {
        decode(&mut io::stdin().lock())
    } else {
        let file = fs::File::open(in_path).unwrap_or_else(|e| {
            eprintln!("mimoid: failed to read '{in_path}': {e}");
            process::exit(1);
        });
        decode(&mut BufReader::new(file))
    }
}

fn run_lower_emet(args: &[String]) {
    #[cfg(not(feature = "emet-frontend"))]
    {
        let _ = args;
        eprintln!("mimoid: 'lower-emet' requires the 'emet-frontend' feature");
        process::exit(2);
    }

    #[cfg(feature = "emet-frontend")]
    {
        let mut input_path: Option<String> = None;
        let mut output_path: Option<String> = None;
        let mut source_path: Option<String> = None;
        let mut parser_path: Option<String> = None;
        let mut input_format = InputFormat::Ast;

        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "-o" => {
                    i += 1;
                    output_path = Some(req_arg(args, i, "-o"));
                }
                "--input-format" => {
                    i += 1;
                    let spec = req_arg(args, i, "--input-format");
                    input_format = match spec.as_str() {
                        "ast" => InputFormat::Ast,
                        "ast-cbor" => InputFormat::AstCbor,
                        _ => {
                            eprintln!(
                                "mimoid: unsupported lower-emet input format '{spec}' (expected ast|ast-cbor)"
                            );
                            process::exit(2);
                        }
                    };
                }
                "--source" => {
                    i += 1;
                    source_path = Some(req_arg(args, i, "--source"));
                }
                "--parser" => {
                    i += 1;
                    parser_path = Some(req_arg(args, i, "--parser"));
                }
                path if input_path.is_none() && !path.starts_with("--") => {
                    input_path = Some(path.to_owned());
                }
                other => {
                    eprintln!("mimoid: unexpected argument '{other}'");
                    process::exit(2);
                }
            }
            i += 1;
        }

        let Some(in_path) = input_path else {
            eprintln!("mimoid: missing input AST path (or '-')");
            process::exit(2);
        };
        let Some(out_path) = output_path else {
            eprintln!("mimoid: missing -o <out.mcore|->");
            process::exit(2);
        };
        if source_path.is_some() != parser_path.is_some() {
            eprintln!("mimoid: --source and --parser must be passed together");
            process::exit(2);
        }

        let module = if input_format == InputFormat::AstCbor {
            with_cbor_input(&in_path, |input| ast::parse_module_cbor(input))
        } else {
            let json = String::from_utf8(read_input_bytes(&in_path)).unwrap_or_else(|e| {
                eprintln!("mimoid: lower-emet input is not valid UTF-8: {e}");
                process::exit(1);
            });
            ast::parse_module_json(&json)
        }
        .unwrap_or_else(|e| {
            eprintln!("mimoid: lower-emet error: {e}");
            process::exit(1);
        });
        let modules = match (source_path.as_deref(), parser_path.as_deref()) {
            (Some(src), Some(parser)) => {
                load_ast_modules_with_imports(module, Path::new(src), Path::new(parser))
                    .unwrap_or_else(|e| {
                        eprintln!("mimoid: lower-emet error: {e}");
                        process::exit(1);
                    })
            }
            _ => vec![module],
        };

        let fc = match emet::lower_modules_to_frontend_core(&modules) {
            Ok(fc) => fc,
            Err(e) => {
                eprintln!("mimoid: lower-emet error: {e}");
                process::exit(1);
            }
        };
        let out_bytes = fc.to_binary_bytes();
        if out_path == "-" {
            if let Err(e) = io::stdout().write_all(&out_bytes) {
                eprintln!("mimoid: failed to write stdout: {e}");
                process::exit(1);
            }
        } else if let Err(e) = fs::write(&out_path, &out_bytes) {
            eprintln!("mimoid: failed to write '{out_path}': {e}");
            process::exit(1);
        }
    }
}

fn run_link(args: &[String]) {
    let mut input_paths: Vec<String> = Vec::new();
    let mut output_path: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => print_compile_help(),
            "-o" => {
                i += 1;
                output_path = Some(req_arg(args, i, "-o"));
            }
            path => input_paths.push(path.to_owned()),
        }
        i += 1;
    }
    if input_paths.is_empty() {
        eprintln!("mimoid link: missing input .mcor path(s)");
        process::exit(2);
    }
    let Some(out_path) = output_path else {
        eprintln!("mimoid link: missing -o <out>");
        process::exit(2);
    };
    let mut buffers = Vec::with_capacity(input_paths.len());
    for p in &input_paths {
        buffers.push(read_input_bytes(p));
    }
    let slices: Vec<&[u8]> = buffers.iter().map(Vec::as_slice).collect();
    let out_bytes = match link_mcore_binaries(&slices) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("mimoid: link error: {e}");
            process::exit(1);
        }
    };
    if out_path == "-" {
        if let Err(e) = io::stdout().write_all(&out_bytes) {
            eprintln!("mimoid: failed to write stdout: {e}");
            process::exit(1);
        }
    } else if let Err(e) = fs::write(&out_path, &out_bytes) {
        eprintln!("mimoid: failed to write '{out_path}': {e}");
        process::exit(1);
    }
}

enum ResolvedInput {
    McoreBinary(Vec<u8>),
    #[cfg(feature = "emet-frontend")]
    AstJson(String),
    AstCbor,
}

fn resolve_legacy_input(
    in_path: &str,
    input_format: InputFormat,
    has_import_options: bool,
) -> ResolvedInput {
    let input_bytes = read_input_bytes(in_path);
    match input_format {
        InputFormat::McoreIr => {
            if !input_bytes.starts_with(MCORE_BIN_MAGIC) {
                eprintln!(
                    "mimoid: --input-format mcore-ir requires MCOR binary input (mcore-ir JSON is removed)"
                );
                process::exit(2);
            }
            ResolvedInput::McoreBinary(input_bytes)
        }
        InputFormat::Auto => {
            if input_bytes.starts_with(MCORE_BIN_MAGIC) {
                if has_import_options {
                    eprintln!(
                        "mimoid: --source and --parser cannot be combined with MCOR binary input"
                    );
                    process::exit(2);
                }
                ResolvedInput::McoreBinary(input_bytes)
            } else {
                #[cfg(not(feature = "emet-frontend"))]
                {
                    eprintln!("mimoid: non-MCOR input requires the 'emet-frontend' feature");
                    process::exit(2);
                }
                #[cfg(feature = "emet-frontend")]
                {
                    let json = match std::str::from_utf8(&input_bytes) {
                        Ok(s) => s.to_owned(),
                        Err(e) => {
                            eprintln!(
                                "mimoid: compile error: input is not MCOR binary or valid UTF-8: {e}"
                            );
                            process::exit(1);
                        }
                    };
                    let root = match parse_json(&json) {
                        Ok(v) => v,
                        Err(e) => {
                            eprintln!("mimoid: compile error: {e}");
                            process::exit(1);
                        }
                    };
                    if !matches!(root, JsonValue::Object(_)) {
                        eprintln!("mimoid: compile error: expected top-level JSON object");
                        process::exit(2);
                    }
                    let has_schema_version = root.get("schema_version").is_some();
                    let has_decls = root.get("decls").is_some();
                    match (has_schema_version, has_decls) {
                        (true, true) => {
                            eprintln!(
                                "mimoid: ambiguous input JSON: contains both 'schema_version' and 'decls'"
                            );
                            process::exit(2);
                        }
                        (true, false) => {
                            eprintln!(
                                "mimoid: deprecated mcore-ir JSON is no longer supported; use MCOR binary format"
                            );
                            process::exit(2);
                        }
                        (false, true) => ResolvedInput::AstJson(json),
                        (false, false) => {
                            eprintln!(
                                "mimoid: cannot auto-detect input format: expected MCOR binary or Emet AST JSON with 'decls'"
                            );
                            process::exit(2);
                        }
                    }
                }
            }
        }
        InputFormat::Ast => {
            #[cfg(not(feature = "emet-frontend"))]
            {
                unreachable!()
            }
            #[cfg(feature = "emet-frontend")]
            {
                if input_bytes.starts_with(MCORE_BIN_MAGIC) {
                    eprintln!(
                        "mimoid: input is MCOR binary, which conflicts with --input-format ast"
                    );
                    process::exit(2);
                }
                let json = match std::str::from_utf8(&input_bytes) {
                    Ok(s) => s.to_owned(),
                    Err(e) => {
                        eprintln!("mimoid: compile error: AST input is not valid UTF-8: {e}");
                        process::exit(1);
                    }
                };
                let root = match parse_json(&json) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("mimoid: compile error: {e}");
                        process::exit(1);
                    }
                };
                if !matches!(root, JsonValue::Object(_)) {
                    eprintln!("mimoid: compile error: expected top-level JSON object");
                    process::exit(2);
                }
                let has_schema_version = root.get("schema_version").is_some();
                let has_decls = root.get("decls").is_some();
                if has_schema_version && !has_decls {
                    eprintln!(
                        "mimoid: deprecated mcore-ir JSON ('schema_version') conflicts with --input-format ast"
                    );
                    process::exit(2);
                }
                ResolvedInput::AstJson(json)
            }
        }
        InputFormat::AstCbor => unreachable!(),
    }
}

fn run_compile(args: &[String]) {
    let mut input_path: Option<String> = None;
    let mut output_path: Option<String> = None;
    let mut source_path: Option<String> = None;
    let mut parser_path: Option<String> = None;
    let mut input_format = InputFormat::Auto;
    let mut link_mcors: Vec<String> = Vec::new();
    let mut linker_mode = LinkerMode::Internal;
    let mut link_inputs: Vec<String> = Vec::new();
    let mut link_args: Vec<String> = Vec::new();
    let mut mimoid_link_path: Option<PathBuf> = None;
    let mut dump_mcore = false;
    let mut dump_mssa = false;
    let mut show_stats = false;
    let mut show_profile = false;
    let mut show_profile_json = false;
    let mut opts = CompileOptions::default();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" => print_compile_help(),
            "-o" => {
                i += 1;
                output_path = Some(req_arg(args, i, "-o"));
            }
            "--input-format" => {
                i += 1;
                let spec = req_arg(args, i, "--input-format");
                match InputFormat::parse(&spec) {
                    Ok(fmt) => input_format = fmt,
                    Err(e) => {
                        eprintln!("mimoid: {e}");
                        process::exit(2);
                    }
                }
            }
            "--source" => {
                i += 1;
                source_path = Some(req_arg(args, i, "--source"));
            }
            "--parser" => {
                i += 1;
                parser_path = Some(req_arg(args, i, "--parser"));
            }
            "--target" => {
                i += 1;
                let spec = req_arg(args, i, "--target");
                match TargetTriple::parse(&spec) {
                    Ok(t) => opts.target = t,
                    Err(e) => {
                        eprintln!("mimoid: {e}");
                        process::exit(2);
                    }
                }
            }
            "--emit" => {
                i += 1;
                let spec = req_arg(args, i, "--emit");
                match EmitKind::parse(&spec) {
                    Ok(e) => opts.emit = e,
                    Err(err) => {
                        eprintln!("mimoid: {err}");
                        process::exit(2);
                    }
                }
            }
            "--linker" => {
                i += 1;
                let spec = req_arg(args, i, "--linker");
                match LinkerMode::parse(&spec) {
                    Ok(m) => linker_mode = m,
                    Err(err) => {
                        eprintln!("mimoid: {err}");
                        process::exit(2);
                    }
                }
            }
            "--link-input" => {
                i += 1;
                link_inputs.push(req_arg(args, i, "--link-input"));
            }
            "-L" => {
                i += 1;
                opts.link_options.library_paths.push(req_arg(args, i, "-L"));
            }
            "-l" => {
                i += 1;
                opts.link_options.libraries.push(req_arg(args, i, "-l"));
            }
            "--gc-sections" => opts.link_options.gc_sections = true,
            "--no-gc-sections" => opts.link_options.gc_sections = false,
            "--icf" => {
                i += 1;
                let spec = req_arg(args, i, "--icf");
                opts.link_options.icf = match spec.as_str() {
                    "safe" => mimoid::native::linker::IcfMode::Safe,
                    "none" => mimoid::native::linker::IcfMode::None,
                    _ => {
                        eprintln!("mimoid: unsupported --icf mode '{spec}' (expected safe|none)");
                        process::exit(2);
                    }
                };
            }
            "--link-arg" => {
                i += 1;
                link_args.push(req_arg(args, i, "--link-arg"));
            }
            "--mimoid-link" => {
                i += 1;
                mimoid_link_path = Some(PathBuf::from(req_arg(args, i, "--mimoid-link")));
            }
            "--link-mcor" => {
                i += 1;
                link_mcors.push(req_arg(args, i, "--link-mcor"));
            }
            "--dump-mcore" => dump_mcore = true,
            "--dump-mssa" => dump_mssa = true,
            "--stats" => show_stats = true,
            "--profile" => show_profile = true,
            "--profile-json" => show_profile_json = true,
            "--no-tail-call" => opts.tail_call_mode = TailCallMode::PlainCall,
            "--no-opt" => opts.optimize = false,
            path if input_path.is_none() => input_path = Some(path.to_owned()),
            other => {
                eprintln!("mimoid: unexpected argument '{other}'");
                process::exit(2);
            }
        }
        i += 1;
    }

    let Some(in_path) = input_path else {
        eprintln!("mimoid: missing input path (or '-')");
        process::exit(2);
    };
    let Some(out_path) = output_path else {
        eprintln!("mimoid: missing -o <out>");
        process::exit(2);
    };

    #[cfg(not(feature = "emet-frontend"))]
    {
        let emet_format = match input_format {
            InputFormat::Ast => Some("ast"),
            InputFormat::AstCbor => Some("ast-cbor"),
            _ => None,
        };
        if let Some(format) = emet_format {
            eprintln!("mimoid: --input-format {format} requires the 'emet-frontend' feature");
            process::exit(2);
        }
        if source_path.is_some() || parser_path.is_some() {
            eprintln!("mimoid: --source and --parser require the 'emet-frontend' feature");
            process::exit(2);
        }
    }

    if input_format == InputFormat::McoreIr && (source_path.is_some() || parser_path.is_some()) {
        eprintln!("mimoid: --source and --parser cannot be combined with --input-format mcore-ir");
        process::exit(2);
    }

    if linker_mode == LinkerMode::Internal {
        if !link_args.is_empty() {
            eprintln!("mimoid: --link-arg requires --linker mold");
            process::exit(2);
        }
        opts.link_options.link_inputs = link_inputs.clone();
    }

    if linker_mode == LinkerMode::Mold {
        if cfg!(target_arch = "wasm32") {
            eprintln!("mimoid: --linker mold is not supported on wasm32 hosts");
            process::exit(2);
        }
        if matches!(
            opts.target,
            TargetTriple::Wasm32UnknownUnknown
                | TargetTriple::Wasm32Wasip1
                | TargetTriple::Wasm32Wasip2
        ) {
            eprintln!(
                "mimoid: --linker mold does not support wasm32 target '{}'",
                opts.target.as_str()
            );
            process::exit(2);
        }
        if !matches!(opts.emit, EmitKind::Auto | EmitKind::Exe) {
            eprintln!("mimoid: --linker mold cannot be combined with non-executable --emit");
            process::exit(2);
        }
    }

    opts.emit_ir_dumps = dump_mcore || dump_mssa;
    opts.enable_profiling = show_profile || show_profile_json;
    let mut effective_opts = opts.clone();
    if linker_mode == LinkerMode::Mold {
        effective_opts.emit = EmitKind::Obj;
    }

    let resolved = if input_format == InputFormat::AstCbor {
        if !link_mcors.is_empty() {
            eprintln!("mimoid: --link-mcor requires MCOR binary primary input");
            process::exit(2);
        }
        ResolvedInput::AstCbor
    } else {
        resolve_legacy_input(
            &in_path,
            input_format,
            source_path.is_some() || parser_path.is_some(),
        )
    };

    let compiled = match resolved {
        ResolvedInput::McoreBinary(input_bytes) => {
            if link_mcors.is_empty() {
                match compile_mcore_binary(&input_bytes, &effective_opts) {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("mimoid: compile error: {e}");
                        process::exit(1);
                    }
                }
            } else {
                let mut extra_bufs = Vec::with_capacity(link_mcors.len());
                for p in &link_mcors {
                    extra_bufs.push(read_input_bytes(p));
                }
                let mut all_slices: Vec<&[u8]> = Vec::with_capacity(1 + extra_bufs.len());
                all_slices.push(&input_bytes);
                for b in &extra_bufs {
                    all_slices.push(b);
                }
                match compile_mcore_binaries(&all_slices, &effective_opts) {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("mimoid: compile error: {e}");
                        process::exit(1);
                    }
                }
            }
        }
        #[cfg(feature = "emet-frontend")]
        ResolvedInput::AstJson(json) => {
            if !link_mcors.is_empty() {
                eprintln!("mimoid: --link-mcor requires MCOR binary primary input");
                process::exit(2);
            }
            if let (Some(src), Some(parser)) = (source_path.as_deref(), parser_path.as_deref()) {
                match compile_with_imports(
                    ast::parse_module_json(&json),
                    Path::new(src),
                    Path::new(parser),
                    &effective_opts,
                ) {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("mimoid: compile error: {e}");
                        process::exit(1);
                    }
                }
            } else {
                match compile_ast_json(&json, &effective_opts) {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("mimoid: compile error: {e}");
                        process::exit(1);
                    }
                }
            }
        }
        ResolvedInput::AstCbor => {
            #[cfg(not(feature = "emet-frontend"))]
            unreachable!();
            #[cfg(feature = "emet-frontend")]
            {
                let result = match (source_path.as_deref(), parser_path.as_deref()) {
                    (Some(src), Some(parser)) => compile_with_imports(
                        with_cbor_input(&in_path, |input| ast::parse_module_cbor(input)),
                        Path::new(src),
                        Path::new(parser),
                        &effective_opts,
                    ),
                    _ => {
                        with_cbor_input(&in_path, |input| compile_ast_cbor(input, &effective_opts))
                            .map_err(|e| e.to_string())
                    }
                };
                result.unwrap_or_else(|e| {
                    eprintln!("mimoid: compile error: {e}");
                    process::exit(1);
                })
            }
        }
    };

    match linker_mode {
        LinkerMode::Internal => {
            if let Err(e) = fs::write(&out_path, &compiled.artifact) {
                eprintln!("mimoid: failed to write '{out_path}': {e}");
                process::exit(1);
            }
            #[cfg(unix)]
            if matches!(
                effective_opts.target,
                TargetTriple::Aarch64AppleDarwin
                    | TargetTriple::Aarch64UnknownLinuxGnu
                    | TargetTriple::X86_64UnknownLinuxGnu
                    | TargetTriple::X86_64UnknownLinuxMusl
            ) && matches!(effective_opts.emit, EmitKind::Auto | EmitKind::Exe)
            {
                use std::os::unix::fs::PermissionsExt;
                if let Err(e) = fs::set_permissions(&out_path, fs::Permissions::from_mode(0o755)) {
                    eprintln!("mimoid: failed to set permissions on '{out_path}': {e}");
                    process::exit(1);
                }
            }
        }
        LinkerMode::Mold => {
            let link_bin = match resolve_mimoid_link(mimoid_link_path.as_deref()) {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("mimoid: {e}");
                    process::exit(1);
                }
            };
            let temp_obj = TempObjGuard {
                path: unique_temp_obj_path(),
            };
            if let Err(e) = fs::write(&temp_obj.path, &compiled.artifact) {
                eprintln!(
                    "mimoid: failed to write temporary object '{}': {e}",
                    temp_obj.path.display()
                );
                process::exit(1);
            }

            let mut cmd = Command::new(&link_bin);
            cmd.arg("--target")
                .arg(opts.target.as_str())
                .arg("-o")
                .arg(&out_path)
                .arg(&temp_obj.path);
            for input in &link_inputs {
                cmd.arg(input);
            }
            for arg in &link_args {
                cmd.arg("--linker-arg").arg(arg);
            }
            let output = match cmd.output() {
                Ok(o) => o,
                Err(e) => {
                    eprintln!(
                        "mimoid: failed to invoke mimoid-link '{}': {e}",
                        link_bin.display()
                    );
                    drop(temp_obj);
                    process::exit(1);
                }
            };
            if !output.status.success() {
                if !output.stderr.is_empty() {
                    let _ = io::stderr().write_all(&output.stderr);
                }
                eprintln!(
                    "mimoid: mimoid-link '{}' failed with status {}",
                    link_bin.display(),
                    output.status
                );
                drop(temp_obj);
                process::exit(output.status.code().unwrap_or(1));
            }
        }
    }

    if dump_mcore {
        eprintln!("=== mCore ===\n{}", compiled.mcore_ir);
    }
    if dump_mssa {
        eprintln!("=== mSSA ===\n{}", compiled.mssa_ir);
    }
    if show_stats {
        eprintln!("=== stats ===\n{:#?}", compiled.stats);
    }
    if show_profile && let Some(profile) = &compiled.profile {
        eprint!("{}", profile.format_report());
    }
    if show_profile_json && let Some(profile) = &compiled.profile {
        eprintln!("{}", profile.to_json_string());
    }
}

fn unique_temp_obj_path() -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    env::temp_dir().join(format!("mimoid_obj_{}_{}_{}.o", process::id(), nanos, seq))
}

fn is_executable_file(path: &Path) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        (meta.permissions().mode() & 0o111) != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn resolve_mimoid_link(explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = explicit {
        if is_executable_file(path) {
            return Ok(path.to_path_buf());
        }
        return Err(format!(
            "specified --mimoid-link '{}' does not exist or is not executable",
            path.display()
        ));
    }

    if let Some(env_val) = env::var_os("MIMOID_LINK_BIN")
        && !env_val.is_empty()
    {
        let p = PathBuf::from(&env_val);
        if is_executable_file(&p) {
            return Ok(p);
        }
        return Err(format!(
            "MIMOID_LINK_BIN '{}' does not exist or is not executable",
            p.display()
        ));
    }

    let bin_name = if cfg!(windows) {
        "mimoid-link.exe"
    } else {
        "mimoid-link"
    };

    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(bin_name);
        if is_executable_file(&sibling) {
            return Ok(sibling);
        }
    }

    if let Some(path_var) = env::var_os("PATH") {
        for dir in env::split_paths(&path_var) {
            let candidate = dir.join(bin_name);
            if is_executable_file(&candidate) {
                return Ok(candidate);
            }
        }
    }

    Err(format!(
        "could not find '{bin_name}' (pass --mimoid-link <path>, set MIMOID_LINK_BIN, place it beside mimoid, or add it to PATH)"
    ))
}

fn req_arg(args: &[String], idx: usize, flag: &str) -> String {
    if idx >= args.len() {
        eprintln!("mimoid: missing value after {flag}");
        process::exit(2);
    }
    args[idx].clone()
}

#[cfg(feature = "emet-frontend")]
fn load_ast_modules_with_imports(
    root_module: ast::Module,
    root_source: &Path,
    parser: &Path,
) -> Result<Vec<ast::Module>, String> {
    let mut visited = BTreeSet::new();
    if let Ok(canon) = fs::canonicalize(root_source) {
        visited.insert(canon);
    } else {
        visited.insert(root_source.to_path_buf());
    }
    let mut modules = Vec::new();
    collect_imports(
        &root_module,
        root_source,
        parser,
        &mut visited,
        &mut modules,
    )?;
    modules.push(root_module);
    Ok(modules)
}

#[cfg(feature = "emet-frontend")]
fn compile_with_imports(
    decoded_root: Result<ast::Module, ast::AstError>,
    root_source: &Path,
    parser: &Path,
    opts: &CompileOptions,
) -> Result<mimoid::CompileOutput, String> {
    let root_module = decoded_root.map_err(|e| e.to_string())?;
    let modules = load_ast_modules_with_imports(root_module, root_source, parser)?;
    compile_modules(&modules, opts).map_err(|e| e.to_string())
}

#[cfg(feature = "emet-frontend")]
fn collect_imports(
    module: &ast::Module,
    current_file: &Path,
    parser: &Path,
    visited: &mut BTreeSet<PathBuf>,
    out: &mut Vec<ast::Module>,
) -> Result<(), String> {
    for decl in &module.decls {
        if let ast::Decl::Import { path } = decl
            && let Some(resolved) = resolve_import_path(current_file, path)
        {
            let key = fs::canonicalize(&resolved).unwrap_or_else(|_| resolved.clone());
            if !visited.insert(key) {
                continue;
            }
            let output = Command::new(parser)
                .arg(&resolved)
                .output()
                .map_err(|e| format!("failed to run parser on '{}': {e}", resolved.display()))?;
            if !output.status.success() {
                let err = String::from_utf8_lossy(&output.stderr);
                return Err(format!("parse error in '{}': {err}", resolved.display()));
            }
            let json = String::from_utf8(output.stdout)
                .map_err(|e| format!("non-UTF8 parser output: {e}"))?;
            let sub = ast::parse_module_json(&json).map_err(|e| e.to_string())?;
            collect_imports(&sub, &resolved, parser, visited, out)?;
            out.push(sub);
        }
    }
    Ok(())
}

#[cfg(feature = "emet-frontend")]
fn resolve_import_path(current_file: &Path, rel: &str) -> Option<PathBuf> {
    let dir = current_file.parent().unwrap_or_else(|| Path::new("."));
    let mut candidates = vec![dir.join(rel)];
    if let Some(parent) = dir.parent() {
        candidates.push(parent.join(rel));
    }
    if let Some(file_name) = Path::new(rel).file_name() {
        candidates.push(dir.join(file_name));
    }
    candidates.into_iter().find(|p| p.is_file())
}
