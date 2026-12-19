use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn shell_command(script: &str) -> Command {
    let mut cmd = if cfg!(windows) {
        if Command::new("sh")
            .arg("-c")
            .arg("true")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            Command::new("sh")
        } else {
            let candidates = [
                r"C:\Program Files\Git\bin\sh.exe",
                r"C:\Program Files\Git\usr\bin\sh.exe",
            ];
            let sh = candidates
                .into_iter()
                .find(|p| std::path::Path::new(p).is_file())
                .unwrap_or("sh");
            Command::new(sh)
        }
    } else {
        Command::new("sh")
    };
    cmd.arg(script);
    cmd
}

fn env_path(path: &std::path::Path) -> String {
    let s = path.to_string_lossy();
    if cfg!(windows) {
        s.replace('\\', "/")
    } else {
        s.into_owned()
    }
}

#[test]
fn adr0113_i1_i2_skipped_tests_count_reports_zero_and_detects_ignore() {
    let root = repo_root();
    let out = shell_command("bin/skipped-tests-count")
        .current_dir(&root)
        .output()
        .expect("run bin/skipped-tests-count");
    assert!(
        out.status.success(),
        "bin/skipped-tests-count failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let count: u64 = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("stdout must be a single integer");
    assert_eq!(count, 0, "expected 0 #[ignore] tests in repository");

    let tmp_dir = root.join("tests/.tmp_adr0113_probe");
    fs::create_dir_all(&tmp_dir).expect("mkdir probe");
    let probe_file = tmp_dir.join("probe.rs");
    let attr = format!("#[{}]", "ignore");
    fs::write(&probe_file, format!("#[test]\n{attr}\nfn probe() {{}}\n")).expect("write probe");

    let out2 = shell_command("bin/skipped-tests-count")
        .current_dir(&root)
        .output()
        .expect("run bin/skipped-tests-count with probe");
    let _ = fs::remove_dir_all(&tmp_dir);
    assert!(out2.status.success());
    let count2: u64 = String::from_utf8_lossy(&out2.stdout)
        .trim()
        .parse()
        .expect("stdout must be a single integer");
    assert_eq!(count2, 1, "expected probe #[ignore] to be counted");
}

#[test]
fn adr0113_i3_check_ci_budget_handles_multiple_rows() {
    let root = repo_root();
    let tmp = std::env::temp_dir().join(format!("adr0113_budget_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let dot_bin = tmp.join(".dotfiles/bin");
    fs::create_dir_all(&dot_bin).expect("mkdir .dotfiles/bin");
    fs::create_dir_all(tmp.join("bin")).expect("mkdir bin");
    fs::create_dir_all(tmp.join("docs")).expect("mkdir docs");
    fs::copy(
        root.join("bin/check-ci-budget"),
        tmp.join("bin/check-ci-budget"),
    )
    .expect("copy check-ci-budget");
    fs::write(tmp.join("docs/budgets.md"), "# 予算\n").expect("write dummy budgets");

    let mock_ok = dot_bin.join("budget-check");
    fs::write(
        &mock_ok,
        "#!/bin/sh\nout=''\nwhile [ \"$#\" -gt 0 ]; do\n  case \"$1\" in --measure-to) shift; out=\"$1\" ;; esac\n  shift\ndone\nprintf 'H\\0371\\nR\\037GitHub Actions CI\\037ADR 0001 A2\\037<=\\037300\\037s\\037<=\\037120\\nR\\037テストの skip 件数\\037ADR 0113 A1\\037<=\\0370\\037count\\037<=\\0370\\n' > \"$out\"\n",
    )
    .expect("write mock budget-check ok");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&mock_ok, fs::Permissions::from_mode(0o755)).expect("chmod mock");
    }

    let gh_out = tmp.join("gh_out.txt");
    let res_ok = shell_command("bin/check-ci-budget")
        .current_dir(&tmp)
        .env("RUNNER_TEMP", env_path(&tmp))
        .env("GITHUB_OUTPUT", env_path(&gh_out))
        .output()
        .expect("run check-ci-budget ok");
    assert!(
        res_ok.status.success(),
        "expected pass on 2 valid rows: {}",
        String::from_utf8_lossy(&res_ok.stderr)
    );
    let gh_text = fs::read_to_string(&gh_out).expect("read GITHUB_OUTPUT");
    assert_eq!(gh_text.trim(), "elapsed_seconds=120");

    fs::write(
        &mock_ok,
        "#!/bin/sh\nout=''\nwhile [ \"$#\" -gt 0 ]; do\n  case \"$1\" in --measure-to) shift; out=\"$1\" ;; esac\n  shift\ndone\nprintf 'H\\0371\\nR\\037GitHub Actions CI\\037ADR 0001 A2\\037<=\\037300\\037s\\037<=\\037120\\nR\\037テストの skip 件数\\037ADR 0113 A1\\037<=\\0370\\037count\\037<=\\0371\\n' > \"$out\"\n",
    )
    .expect("write mock budget-check fail");

    let res_fail = shell_command("bin/check-ci-budget")
        .current_dir(&tmp)
        .env("RUNNER_TEMP", env_path(&tmp))
        .output()
        .expect("run check-ci-budget fail");
    let _ = fs::remove_dir_all(&tmp);
    assert!(
        !res_fail.status.success(),
        "expected failure when skipped test count > 0"
    );
}
