//! Emet standard library build driver (`mimoid-emet`, ADR 0112).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

/// `emet` コンパイラバイナリの解決元。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmetCompilerSource {
    /// 環境変数 `EMET_BIN` で明示指定された実行ファイル。
    ExplicitBin(PathBuf),
    /// `languages/emet/lib/Cargo.toml` からビルドして得る実行ファイル。
    FetchedManifest(PathBuf),
}

/// 既定の並列実行数（`available_parallelism` を `1..=8` にクランプ）。
pub fn default_jobs() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get().clamp(1, 8))
        .unwrap_or(1)
}

/// Emet 標準ライブラリビルドの設定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmetStdlibConfig {
    /// 取得済みライブラリディレクトリ（既定: `languages/emet/lib`）。
    pub lib_dir: PathBuf,
    /// `emet` コンパイラの解決元。
    pub compiler: EmetCompilerSource,
    /// `--stdlib` フラグを付与するか（既定: `true`）。
    pub use_stdlib_flag: bool,
    /// 出力形式（`mcor`, `mcore-ir`, `wasm`, `wasi`, `obj`, `staticlib`, `exe`, `json`）。
    pub format: String,
    /// ターゲットトリプル（例: `aarch64-apple-darwin`）。
    pub target: Option<String>,
    /// 並列実行数（既定: `default_jobs()`）。
    pub jobs: usize,
    /// 中間生成物を書き出す出力ディレクトリ。
    pub out_dir: PathBuf,
}

impl EmetStdlibConfig {
    /// `EMET_BIN` 環境変数を優先して設定を構築する。
    pub fn from_env(lib_dir: PathBuf, out_dir: PathBuf) -> Self {
        let emet_bin = std::env::var("EMET_BIN").ok();
        let compiler = resolve_compiler_source(&lib_dir, emet_bin.as_deref());
        Self {
            lib_dir,
            compiler,
            use_stdlib_flag: true,
            format: "mcor".to_string(),
            target: None,
            jobs: default_jobs(),
            out_dir,
        }
    }
}

/// `EMET_BIN` が非空なら `ExplicitBin`、未設定・空なら `FetchedManifest` を返す。
pub fn resolve_compiler_source(lib_dir: &Path, emet_bin_env: Option<&str>) -> EmetCompilerSource {
    match emet_bin_env.map(str::trim).filter(|s| !s.is_empty()) {
        Some(bin) => EmetCompilerSource::ExplicitBin(PathBuf::from(bin)),
        None => EmetCompilerSource::FetchedManifest(lib_dir.join("Cargo.toml")),
    }
}

/// 単一 `.emet` ファイルのコンパイル結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmetFileResult {
    /// 対象ファイルパス（`stdlib/` 相対または絶対パス）。
    pub source_path: PathBuf,
    /// 終了コードが 0 で出力ファイルが生成されたか。
    pub succeeded: bool,
    /// 失敗時の標準エラー出力要約。
    pub diagnostic: Option<String>,
}

/// 標準ライブラリ全体のビルド集計結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmetBuildReport {
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub results: Vec<EmetFileResult>,
}

/// `stdlib_dir` 配下の `.emet` ファイルを再帰的に収集し、辞書順で返す。
pub fn collect_stdlib_sources(stdlib_dir: &Path) -> io::Result<Vec<PathBuf>> {
    if !stdlib_dir.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("stdlib directory not found: {}", stdlib_dir.display()),
        ));
    }
    let mut files = Vec::new();
    collect_emet_files_recursive(stdlib_dir, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_emet_files_recursive(dir: &Path, acc: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_emet_files_recursive(&path, acc)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("emet") {
            acc.push(path);
        }
    }
    Ok(())
}

/// `EmetCompilerSource` から実行可能な `emet` バイナリパスを解決する。
pub fn resolve_emet_binary(source: &EmetCompilerSource) -> Result<PathBuf, String> {
    match source {
        EmetCompilerSource::ExplicitBin(path) => {
            if !path.exists() {
                return Err(format!("EMET_BIN not found: {}", path.display()));
            }
            Ok(path.clone())
        }
        EmetCompilerSource::FetchedManifest(manifest_path) => {
            if !manifest_path.is_file() {
                return Err(format!(
                    "fetched emet manifest not found: {}",
                    manifest_path.display()
                ));
            }
            let manifest_dir = manifest_path
                .parent()
                .ok_or_else(|| "invalid manifest path".to_string())?;
            let abs_manifest_dir = fs::canonicalize(manifest_dir)
                .map_err(|e| format!("failed to canonicalize {}: {e}", manifest_dir.display()))?;
            let target_dir = abs_manifest_dir.join("target");
            let bin_name = if cfg!(windows) { "emet.exe" } else { "emet" };
            let bin_path = target_dir.join("release").join(bin_name);
            if bin_path.is_file() {
                return Ok(bin_path);
            }

            let stage_dir = create_isolated_build_stage(&abs_manifest_dir, manifest_path)?;
            let status = Command::new("cargo")
                .arg("build")
                .arg("--locked")
                .arg("--release")
                .arg("--manifest-path")
                .arg(stage_dir.join("Cargo.toml"))
                .env("CARGO_TARGET_DIR", &target_dir)
                .status()
                .map_err(|e| format!("failed to invoke cargo build for emet: {e}"))?;
            let _ = fs::remove_dir_all(&stage_dir);

            if !status.success() {
                return Err(format!(
                    "cargo build --release failed for {}",
                    manifest_path.display()
                ));
            }
            if !bin_path.is_file() {
                return Err(format!(
                    "built emet binary not found: {}",
                    bin_path.display()
                ));
            }
            Ok(bin_path)
        }
    }
}

fn create_isolated_build_stage(
    abs_manifest_dir: &Path,
    manifest_path: &Path,
) -> Result<PathBuf, String> {
    let stage_dir = std::env::temp_dir().join(format!("mimoid-emet-stage-{}", std::process::id()));
    if stage_dir.exists() {
        let _ = fs::remove_dir_all(&stage_dir);
    }
    fs::create_dir_all(&stage_dir)
        .map_err(|e| format!("failed to create stage dir {}: {e}", stage_dir.display()))?;

    let mut manifest_text = fs::read_to_string(manifest_path)
        .map_err(|e| format!("failed to read {}: {e}", manifest_path.display()))?;
    if !manifest_text.contains("[workspace]") {
        manifest_text.push_str("\n[workspace]\n");
    }
    fs::write(stage_dir.join("Cargo.toml"), manifest_text)
        .map_err(|e| format!("failed to write staged Cargo.toml: {e}"))?;

    for entry in ["Cargo.lock", "build.rs", "src", "grammar"] {
        let src = abs_manifest_dir.join(entry);
        let dst = stage_dir.join(entry);
        if src.exists() {
            link_stage_entry(&src, &dst)?;
        }
    }
    Ok(stage_dir)
}

#[cfg(unix)]
fn link_stage_entry(src: &Path, dst: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(src, dst).map_err(|e| {
        format!(
            "failed to symlink {} -> {}: {e}",
            src.display(),
            dst.display()
        )
    })
}

#[cfg(not(unix))]
fn link_stage_entry(src: &Path, dst: &Path) -> Result<(), String> {
    if src.is_dir() {
        fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
        for entry in fs::read_dir(src).map_err(|e| format!("readdir {}: {e}", src.display()))? {
            let entry = entry.map_err(|e| format!("entry: {e}"))?;
            link_stage_entry(&entry.path(), &dst.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(src, dst)
            .map(|_| ())
            .map_err(|e| format!("copy {} -> {}: {e}", src.display(), dst.display()))
    }
}

/// 設定に従って Emet 標準ライブラリ全体をコンパイルする。
pub fn build_stdlib(config: &EmetStdlibConfig) -> Result<EmetBuildReport, String> {
    let emit_spec = parse_emit_spec(&config.format)?;
    if let Some(target) = config.target.as_deref() {
        validate_target(target)?;
    }
    if config.jobs == 0 {
        return Err("jobs must be at least 1".to_string());
    }

    let stdlib_dir = config.lib_dir.join("stdlib");
    let sources = collect_stdlib_sources(&stdlib_dir)
        .map_err(|e| format!("failed to scan {}: {e}", stdlib_dir.display()))?;
    if sources.is_empty() {
        return Err(format!(
            "no .emet files found under {}",
            stdlib_dir.display()
        ));
    }

    let emet_bin = resolve_emet_binary(&config.compiler)?;
    fs::create_dir_all(&config.out_dir)
        .map_err(|e| format!("failed to create out_dir {}: {e}", config.out_dir.display()))?;

    let worker_count = config.jobs.min(sources.len()).max(1);
    let next_idx = AtomicUsize::new(0);
    let mut indexed_results: Vec<(usize, EmetFileResult)> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..worker_count)
            .map(|_| {
                let emet_bin = &emet_bin;
                let stdlib_dir = &stdlib_dir;
                let sources = &sources;
                let next_idx = &next_idx;
                scope.spawn(move || {
                    let mut local = Vec::new();
                    loop {
                        let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                        if idx >= sources.len() {
                            break;
                        }
                        let res = compile_single_file(
                            emet_bin,
                            stdlib_dir,
                            &sources[idx],
                            config,
                            emit_spec,
                        );
                        local.push((idx, res));
                    }
                    local
                })
            })
            .collect();

        handles
            .into_iter()
            .flat_map(|h| h.join().expect("worker thread panicked"))
            .collect()
    });
    indexed_results.sort_by_key(|(idx, _)| *idx);
    let results: Vec<EmetFileResult> = indexed_results.into_iter().map(|(_, r)| r).collect();

    let total = results.len();
    let passed = results.iter().filter(|r| r.succeeded).count();
    let failed = total - passed;

    Ok(EmetBuildReport {
        total,
        passed,
        failed,
        results,
    })
}

/// `--emit` / `--format` 指定の解決結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmitSpec {
    pub emit_kind: &'static str,
    pub diag_format: Option<&'static str>,
    pub default_target: Option<&'static str>,
    pub ext: &'static str,
}

/// 出力形式・`--emit` 指定を検証し、`emet build` 用の引数仕様へ変換する。
pub fn parse_emit_spec(format: &str) -> Result<EmitSpec, String> {
    match format {
        "mcor" | "mcore-ir" => Ok(EmitSpec {
            emit_kind: "mcore-ir",
            diag_format: None,
            default_target: None,
            ext: "mcor",
        }),
        "wasm" => Ok(EmitSpec {
            emit_kind: "wasm",
            diag_format: None,
            default_target: None,
            ext: "wasm",
        }),
        "wasi" => Ok(EmitSpec {
            emit_kind: "wasm",
            diag_format: None,
            default_target: Some("wasm32-wasip1"),
            ext: "wasm",
        }),
        "obj" => Ok(EmitSpec {
            emit_kind: "obj",
            diag_format: None,
            default_target: None,
            ext: "o",
        }),
        "staticlib" => Ok(EmitSpec {
            emit_kind: "staticlib",
            diag_format: None,
            default_target: None,
            ext: "a",
        }),
        "exe" => Ok(EmitSpec {
            emit_kind: "exe",
            diag_format: None,
            default_target: None,
            ext: if cfg!(windows) { "exe" } else { "" },
        }),
        "json" => Ok(EmitSpec {
            emit_kind: "mcore-ir",
            diag_format: Some("json"),
            default_target: None,
            ext: "mcor",
        }),
        other => Err(format!(
            "unsupported format/emit `{other}` (expected mcor, mcore-ir, wasm, wasi, obj, staticlib, exe, or json)"
        )),
    }
}

const SUPPORTED_TARGETS: &[&str] = &[
    "wasm32-unknown-unknown",
    "wasm32-wasip1",
    "wasm32-wasip2",
    "aarch64-apple-darwin",
    "aarch64-unknown-linux-gnu",
    "x86_64-unknown-linux-gnu",
    "x86_64-unknown-linux-musl",
];

/// `--target` トリプルを検証する。
pub fn validate_target(target: &str) -> Result<(), String> {
    if SUPPORTED_TARGETS.contains(&target) {
        Ok(())
    } else {
        Err(format!(
            "unsupported target `{target}` (expected one of: {})",
            SUPPORTED_TARGETS.join(", ")
        ))
    }
}

fn compile_single_file(
    emet_bin: &Path,
    stdlib_dir: &Path,
    source_path: &Path,
    config: &EmetStdlibConfig,
    emit_spec: EmitSpec,
) -> EmetFileResult {
    let rel = source_path.strip_prefix(stdlib_dir).unwrap_or(source_path);
    let out_file = config.out_dir.join(rel).with_extension(emit_spec.ext);

    if let Some(parent) = out_file.parent()
        && let Err(e) = fs::create_dir_all(parent)
    {
        return EmetFileResult {
            source_path: rel.to_path_buf(),
            succeeded: false,
            diagnostic: Some(format!("failed to create output directory: {e}")),
        };
    }

    let mut cmd = Command::new(emet_bin);
    cmd.arg("build").arg(source_path);
    if config.use_stdlib_flag {
        cmd.arg("--stdlib");
    }
    if let Some(target) = config.target.as_deref().or(emit_spec.default_target) {
        cmd.arg("--target").arg(target);
    }
    cmd.arg("--emit").arg(emit_spec.emit_kind);
    if let Some(fmt) = emit_spec.diag_format {
        cmd.arg("--format").arg(fmt);
    }
    cmd.arg("-o").arg(&out_file);

    match cmd.output() {
        Ok(output) => {
            let succeeded = output.status.success() && out_file.is_file();
            let diagnostic = if succeeded {
                None
            } else {
                let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
                if stderr.is_empty() {
                    Some(format!("exit status: {}", output.status))
                } else {
                    Some(summarize_diagnostic(&stderr))
                }
            };
            EmetFileResult {
                source_path: rel.to_path_buf(),
                succeeded,
                diagnostic,
            }
        }
        Err(e) => EmetFileResult {
            source_path: rel.to_path_buf(),
            succeeded: false,
            diagnostic: Some(format!("failed to execute {}: {e}", emet_bin.display())),
        },
    }
}

fn summarize_diagnostic(stderr: &str) -> String {
    let first_lines: Vec<&str> = stderr.lines().take(5).collect();
    first_lines.join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("{prefix}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn adr0112_i2_no_external_crate_dependencies() {
        let cargo_toml = include_str!("../Cargo.toml");
        let mut in_deps = false;
        let mut deps = Vec::new();
        for raw_line in cargo_toml.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') {
                in_deps = line == "[dependencies]";
                continue;
            }
            if in_deps && let Some((key, _)) = line.split_once('=') {
                deps.push(key.trim().to_string());
            }
        }
        deps.sort();
        assert!(
            deps.is_empty(),
            "mimoid-emet must have no external or unused crate dependencies, found: {deps:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn adr0112_i3_emet_bin_env_overrides_fetched_manifest() {
        use std::os::unix::fs::PermissionsExt;

        let root = unique_temp_dir("adr0112-i3");
        let lib_dir = root.join("lib");
        let stdlib_dir = lib_dir.join("stdlib");
        let out_dir = root.join("out");
        fs::create_dir_all(&stdlib_dir).expect("create stdlib");
        fs::write(stdlib_dir.join("Sample.emet"), "module Sample\n").expect("write Sample.emet");

        let log_file = root.join("mock_invocations.log");
        let mock_bin = root.join("mock-emet");
        let script = format!(
            "#!/bin/sh\nset -eu\nprintf '%s\\n' \"$*\" >> '{}'\nout=''\nprev=''\nfor arg in \"$@\"; do\n  if [ \"$prev\" = '-o' ]; then\n    out=\"$arg\"\n  fi\n  prev=\"$arg\"\ndone\nif [ -n \"$out\" ]; then\n  mkdir -p \"$(dirname \"$out\")\"\n  printf 'MCOR' > \"$out\"\nfi\n",
            log_file.display()
        );
        fs::write(&mock_bin, script).expect("write mock-emet");
        let mut perms = fs::metadata(&mock_bin).expect("metadata").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&mock_bin, perms).expect("chmod");

        let compiler = resolve_compiler_source(&lib_dir, Some(mock_bin.to_str().expect("utf8")));
        assert_eq!(compiler, EmetCompilerSource::ExplicitBin(mock_bin.clone()));

        let mut config = EmetStdlibConfig::from_env(lib_dir.clone(), out_dir);
        config.compiler = compiler;
        config.use_stdlib_flag = true;
        config.format = "mcor".to_string();
        let report = build_stdlib(&config).expect("build_stdlib should succeed");
        assert_eq!(report.total, 1);
        assert_eq!(report.passed, 1);
        assert_eq!(report.failed, 0);

        let logged = fs::read_to_string(&log_file).expect("read log");
        let lines: Vec<&str> = logged.lines().collect();
        assert_eq!(lines.len(), 1, "mock-emet should be called exactly once");
        assert!(
            lines[0].contains("--stdlib"),
            "invocation must pass --stdlib: {}",
            lines[0]
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adr0112_i4_empty_stdlib_dir_returns_error() {
        let root = unique_temp_dir("adr0112-i4");
        let lib_dir = root.join("lib");
        let stdlib_dir = lib_dir.join("stdlib");
        fs::create_dir_all(&stdlib_dir).expect("create empty stdlib");

        let mut config = EmetStdlibConfig::from_env(lib_dir, root.join("out"));
        config.compiler = EmetCompilerSource::ExplicitBin(PathBuf::from("/nonexistent/emet"));
        config.use_stdlib_flag = true;
        config.format = "mcor".to_string();
        let err = build_stdlib(&config).expect_err("empty stdlib must fail");
        assert!(
            err.contains("no .emet files found"),
            "unexpected err: {err}"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    fn create_mock_emet(script_path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        fs::write(script_path, body).expect("write mock-emet");
        let mut perms = fs::metadata(script_path).expect("metadata").permissions();
        perms.set_mode(0o755);
        fs::set_permissions(script_path, perms).expect("chmod");
    }

    #[cfg(unix)]
    #[test]
    fn adr0117_i1_parallel_results_match_sequential() {
        let root = unique_temp_dir("adr0117-i1");
        let lib_dir = root.join("lib");
        let stdlib_dir = lib_dir.join("stdlib");
        fs::create_dir_all(stdlib_dir.join("Sub")).expect("create stdlib");
        for name in [
            "A.emet",
            "B.emet",
            "C.emet",
            "Sub/D.emet",
            "Sub/E.emet",
            "F.emet",
        ] {
            fs::write(stdlib_dir.join(name), format!("module {name}\n")).expect("write .emet");
        }

        let mock_bin = root.join("mock-emet");
        create_mock_emet(
            &mock_bin,
            "#!/bin/sh\nset -eu\nsrc=\"$2\"\nout=''\nprev=''\nfor arg in \"$@\"; do\n  if [ \"$prev\" = '-o' ]; then\n    out=\"$arg\"\n  fi\n  prev=\"$arg\"\ndone\ncase \"$src\" in\n  *C.emet)\n    echo 'simulated failure on C.emet' >&2\n    exit 1\n    ;;\nesac\nmkdir -p \"$(dirname \"$out\")\"\nprintf 'MCOR' > \"$out\"\n",
        );

        let mut seq_config = EmetStdlibConfig::from_env(lib_dir.clone(), root.join("out-seq"));
        seq_config.compiler = EmetCompilerSource::ExplicitBin(mock_bin.clone());
        seq_config.jobs = 1;
        let seq_report = build_stdlib(&seq_config).expect("sequential build should succeed");

        let mut par_config = EmetStdlibConfig::from_env(lib_dir, root.join("out-par"));
        par_config.compiler = EmetCompilerSource::ExplicitBin(mock_bin);
        par_config.jobs = 4;
        let par_report = build_stdlib(&par_config).expect("parallel build should succeed");

        assert_eq!(seq_report.total, 6);
        assert_eq!(seq_report.passed, 5);
        assert_eq!(seq_report.failed, 1);
        assert_eq!(par_report, seq_report);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn adr0117_i2_rejects_unknown_format_and_emit() {
        assert!(parse_emit_spec("unknown").is_err());
        assert!(validate_target("unknown-target").is_err());

        let root = unique_temp_dir("adr0117-i2");
        let lib_dir = root.join("lib");
        let stdlib_dir = lib_dir.join("stdlib");
        fs::create_dir_all(&stdlib_dir).expect("create stdlib");
        fs::write(stdlib_dir.join("Sample.emet"), "module Sample\n").expect("write Sample.emet");

        let mut bad_format = EmetStdlibConfig::from_env(lib_dir.clone(), root.join("out"));
        bad_format.compiler = EmetCompilerSource::ExplicitBin(PathBuf::from("/nonexistent/emet"));
        bad_format.format = "unknown".to_string();
        assert!(build_stdlib(&bad_format).is_err());

        let mut bad_target = EmetStdlibConfig::from_env(lib_dir, root.join("out2"));
        bad_target.compiler = EmetCompilerSource::ExplicitBin(PathBuf::from("/nonexistent/emet"));
        bad_target.target = Some("unknown-target".to_string());
        assert!(build_stdlib(&bad_target).is_err());

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn adr0117_i3_native_target_and_emit_args() {
        let root = unique_temp_dir("adr0117-i3");
        let lib_dir = root.join("lib");
        let stdlib_dir = lib_dir.join("stdlib");
        let out_dir = root.join("out");
        fs::create_dir_all(&stdlib_dir).expect("create stdlib");
        fs::write(stdlib_dir.join("Sample.emet"), "module Sample\n").expect("write Sample.emet");

        let log_file = root.join("mock_invocations.log");
        let mock_bin = root.join("mock-emet");
        let script = format!(
            "#!/bin/sh\nset -eu\nprintf '%s\\n' \"$*\" >> '{}'\nout=''\nprev=''\nfor arg in \"$@\"; do\n  if [ \"$prev\" = '-o' ]; then\n    out=\"$arg\"\n  fi\n  prev=\"$arg\"\ndone\nmkdir -p \"$(dirname \"$out\")\"\nprintf 'OBJ' > \"$out\"\n",
            log_file.display()
        );
        create_mock_emet(&mock_bin, &script);

        let mut config = EmetStdlibConfig::from_env(lib_dir, out_dir.clone());
        config.compiler = EmetCompilerSource::ExplicitBin(mock_bin);
        config.format = "obj".to_string();
        config.target = Some("aarch64-apple-darwin".to_string());
        config.jobs = 2;

        let report = build_stdlib(&config).expect("build_stdlib should succeed");
        assert_eq!(report.total, 1);
        assert_eq!(report.passed, 1);
        assert_eq!(report.failed, 0);
        assert!(out_dir.join("Sample.o").is_file(), "expected Sample.o");

        let logged = fs::read_to_string(&log_file).expect("read log");
        assert!(
            logged.contains("--target aarch64-apple-darwin"),
            "missing --target in: {logged}"
        );
        assert!(
            logged.contains("--emit obj"),
            "missing --emit obj in: {logged}"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
