//! Emet standard library build driver (`mimoid-emet`, ADR 0112).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// `emet` コンパイラバイナリの解決元。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmetCompilerSource {
    /// 環境変数 `EMET_BIN` で明示指定された実行ファイル。
    ExplicitBin(PathBuf),
    /// `languages/emet/lib/Cargo.toml` からビルドして得る実行ファイル。
    FetchedManifest(PathBuf),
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
    /// 出力形式（例: `"json"` または `"mcor"`）。
    pub format: String,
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

    let results: Vec<EmetFileResult> = sources
        .iter()
        .map(|src| compile_single_file(&emet_bin, &stdlib_dir, src, config))
        .collect();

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

fn format_emit_args(format: &str) -> (&'static str, Option<&'static str>, &'static str) {
    match format {
        "mcor" | "mcore-ir" => ("mcore-ir", None, "mcor"),
        "wasm" => ("wasm", None, "wasm"),
        "json" => ("mcore-ir", Some("json"), "mcor"),
        _ => ("mcore-ir", None, "mcor"),
    }
}

fn compile_single_file(
    emet_bin: &Path,
    stdlib_dir: &Path,
    source_path: &Path,
    config: &EmetStdlibConfig,
) -> EmetFileResult {
    let rel = source_path.strip_prefix(stdlib_dir).unwrap_or(source_path);
    let (emit_kind, diag_format, ext) = format_emit_args(config.format.as_str());
    let out_file = config.out_dir.join(rel).with_extension(ext);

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
    cmd.arg("--emit").arg(emit_kind);
    if let Some(fmt) = diag_format {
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
        assert_eq!(
            deps,
            vec!["mimoid".to_string(), "mimoid-lang-common".to_string()],
            "mimoid-emet must only depend on mimoid and mimoid-lang-common"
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

        let config = EmetStdlibConfig {
            lib_dir: lib_dir.clone(),
            compiler,
            use_stdlib_flag: true,
            format: "mcor".to_string(),
            out_dir,
        };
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

        let config = EmetStdlibConfig {
            lib_dir,
            compiler: EmetCompilerSource::ExplicitBin(PathBuf::from("/nonexistent/emet")),
            use_stdlib_flag: true,
            format: "mcor".to_string(),
            out_dir: root.join("out"),
        };
        let err = build_stdlib(&config).expect_err("empty stdlib must fail");
        assert!(
            err.contains("no .emet files found"),
            "unexpected err: {err}"
        );

        let _ = fs::remove_dir_all(&root);
    }
}
