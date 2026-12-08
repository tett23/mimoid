use mimoid::{
    CompileOptions, EmitKind, TailCallMode, TargetTriple, ast, compile_ast_json, compile_modules,
};
use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{self, Command};

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() <= 1 {
        println!("mimoid {}", mimoid::version());
        return;
    }

    if args[1] != "compile" {
        eprintln!(
            "usage: mimoid compile <ast.json|-> -o <out> [--target <triple>] [--emit <auto|exe|obj>] [--source <file.emet>] [--parser <emet-parse>] [--dump-mcore] [--dump-mssa] [--stats] [--no-tail-call] [--no-opt]"
        );
        process::exit(2);
    }

    let mut input_path: Option<String> = None;
    let mut output_path: Option<String> = None;
    let mut source_path: Option<String> = None;
    let mut parser_path: Option<String> = None;
    let mut dump_mcore = false;
    let mut dump_mssa = false;
    let mut show_stats = false;
    let mut opts = CompileOptions::default();

    let mut i = 2;
    while i < args.len() {
        match args[i].as_str() {
            "-o" => {
                i += 1;
                output_path = Some(req_arg(&args, i, "-o"));
            }
            "--source" => {
                i += 1;
                source_path = Some(req_arg(&args, i, "--source"));
            }
            "--parser" => {
                i += 1;
                parser_path = Some(req_arg(&args, i, "--parser"));
            }
            "--target" => {
                i += 1;
                let spec = req_arg(&args, i, "--target");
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
                let spec = req_arg(&args, i, "--emit");
                match EmitKind::parse(&spec) {
                    Ok(e) => opts.emit = e,
                    Err(err) => {
                        eprintln!("mimoid: {err}");
                        process::exit(2);
                    }
                }
            }
            "--dump-mcore" => dump_mcore = true,
            "--dump-mssa" => dump_mssa = true,
            "--stats" => show_stats = true,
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
        eprintln!("mimoid: missing input AST JSON path (or '-')");
        process::exit(2);
    };
    let Some(out_path) = output_path else {
        eprintln!("mimoid: missing -o <out.wasm>");
        process::exit(2);
    };

    let json = if in_path == "-" {
        let mut buf = String::new();
        if let Err(e) = io::stdin().read_to_string(&mut buf) {
            eprintln!("mimoid: failed to read stdin: {e}");
            process::exit(1);
        }
        buf
    } else {
        match fs::read_to_string(&in_path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("mimoid: failed to read '{in_path}': {e}");
                process::exit(1);
            }
        }
    };

    let compiled =
        if let (Some(src), Some(parser)) = (source_path.as_deref(), parser_path.as_deref()) {
            match compile_with_imports(&json, Path::new(src), Path::new(parser), &opts) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("mimoid: compile error: {e}");
                    process::exit(1);
                }
            }
        } else {
            match compile_ast_json(&json, &opts) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("mimoid: compile error: {e}");
                    process::exit(1);
                }
            }
        };

    if let Err(e) = fs::write(&out_path, &compiled.artifact) {
        eprintln!("mimoid: failed to write '{out_path}': {e}");
        process::exit(1);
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
}

fn req_arg(args: &[String], idx: usize, flag: &str) -> String {
    if idx >= args.len() {
        eprintln!("mimoid: missing value after {flag}");
        process::exit(2);
    }
    args[idx].clone()
}

fn compile_with_imports(
    root_json: &str,
    root_source: &Path,
    parser: &Path,
    opts: &CompileOptions,
) -> Result<mimoid::CompileOutput, String> {
    let root_module = ast::parse_module_json(root_json).map_err(|e| e.to_string())?;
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
    compile_modules(&modules, opts).map_err(|e| e.to_string())
}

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
