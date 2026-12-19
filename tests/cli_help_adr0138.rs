use mimoid::TargetTriple;
use mimoid::json::{JsonValue, parse_json};
use std::process::{Command, Output};

fn run_mimoid(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mimoid"))
        .args(args)
        .output()
        .expect("failed to execute mimoid binary")
}

fn assert_ai_help_document(
    json_str: &str,
    expected_command: &str,
    expected_path: &[&str],
) -> JsonValue {
    let val = parse_json(json_str).expect("stdout must be valid JSON");
    let required_fields = [
        "schema_version",
        "command",
        "path",
        "about",
        "usage",
        "args",
        "options",
        "subcommands",
        "examples",
    ];
    for field in required_fields {
        assert!(
            val.get(field).is_some(),
            "missing required field '{field}' in JSON: {json_str}"
        );
    }

    assert_eq!(
        val.get("schema_version").and_then(JsonValue::as_str),
        Some("1"),
        "schema_version must be '1'"
    );
    assert_eq!(
        val.get("command").and_then(JsonValue::as_str),
        Some(expected_command),
        "unexpected command field"
    );

    let path_items: Vec<&str> = val
        .get("path")
        .and_then(JsonValue::as_array)
        .expect("path must be an array")
        .iter()
        .map(|v| v.as_str().expect("path elements must be strings"))
        .collect();
    assert_eq!(path_items, expected_path, "unexpected path field");

    assert!(
        val.get("usage")
            .and_then(JsonValue::as_str)
            .is_some_and(|s| !s.is_empty()),
        "usage must be a non-empty string"
    );
    assert!(val.get("args").and_then(JsonValue::as_array).is_some());
    assert!(val.get("options").and_then(JsonValue::as_array).is_some());
    assert!(
        val.get("subcommands")
            .and_then(JsonValue::as_array)
            .is_some()
    );
    assert!(val.get("examples").and_then(JsonValue::as_array).is_some());

    val
}

#[test]
fn adr0138_i1_help_defaults_to_human_and_rejects_conflicting_flags() {
    let help_default = run_mimoid(&["help"]);
    let help_human = run_mimoid(&["help", "--human"]);

    assert!(help_default.status.success(), "mimoid help should exit 0");
    assert!(
        help_human.status.success(),
        "mimoid help --human should exit 0"
    );
    assert!(help_default.stderr.is_empty());
    assert!(help_human.stderr.is_empty());
    assert_eq!(help_default.stdout, help_human.stdout);

    let conflict = run_mimoid(&["help", "--human", "--ai"]);
    assert!(
        !conflict.status.success(),
        "mimoid help --human --ai must fail"
    );
    assert!(
        conflict.stdout.is_empty(),
        "conflicting flags must not write to stdout"
    );
    assert!(
        !conflict.stderr.is_empty(),
        "conflicting flags must write error to stderr"
    );
}

#[test]
fn adr0138_i2_no_args_outputs_human_help_with_ai_guidance() {
    let out = run_mimoid(&[]);
    assert!(out.status.success(), "no-args mimoid should exit 0");
    assert!(
        out.stderr.is_empty(),
        "no-args mimoid stderr should be empty"
    );

    let stdout = String::from_utf8(out.stdout).expect("stdout must be UTF-8");
    assert!(
        stdout.contains("Usage:"),
        "missing Usage section in:\n{stdout}"
    );
    assert!(
        stdout.contains("Commands:"),
        "missing Commands section in:\n{stdout}"
    );
    assert!(
        stdout.contains("AI Help:"),
        "missing AI Help section in:\n{stdout}"
    );
    assert!(
        stdout.contains("mimoid help [<SUBCOMMAND>...] --ai"),
        "missing --ai guidance in:\n{stdout}"
    );
}

#[test]
fn adr0138_i3_help_ai_outputs_valid_json_for_root_and_subcommands() {
    let root_out = run_mimoid(&["help", "--ai"]);
    assert!(root_out.status.success());
    assert!(root_out.stderr.is_empty());
    let root_stdout = String::from_utf8(root_out.stdout).expect("UTF-8");
    let root_json = assert_ai_help_document(&root_stdout, "mimoid", &["mimoid"]);

    let subcommands: Vec<&str> = root_json
        .get("subcommands")
        .and_then(JsonValue::as_array)
        .unwrap()
        .iter()
        .filter_map(|s| s.get("name").and_then(JsonValue::as_str))
        .collect();
    for expected in ["compile", "link", "lower-emet", "help"] {
        assert!(
            subcommands.contains(&expected),
            "root subcommands missing '{expected}': {subcommands:?}"
        );
    }

    for (sub, path) in [
        ("compile", &["mimoid", "compile"][..]),
        ("link", &["mimoid", "link"][..]),
        ("lower-emet", &["mimoid", "lower-emet"][..]),
        ("help", &["mimoid", "help"][..]),
    ] {
        let out = run_mimoid(&["help", sub, "--ai"]);
        assert!(out.status.success(), "mimoid help {sub} --ai should exit 0");
        assert!(out.stderr.is_empty());
        let stdout = String::from_utf8(out.stdout).expect("UTF-8");
        let doc = assert_ai_help_document(&stdout, sub, path);
        if sub == "compile" {
            let options = doc
                .get("options")
                .and_then(JsonValue::as_array)
                .expect("options must be an array");
            let target_opt = options
                .iter()
                .find(|o| o.get("long").and_then(JsonValue::as_str) == Some("target"))
                .expect("compile options must include --target");
            let target_values: Vec<&str> = target_opt
                .get("possible_values")
                .and_then(JsonValue::as_array)
                .expect("--target possible_values must be an array")
                .iter()
                .map(|v| v.as_str().expect("target value must be string"))
                .collect();
            let expected_targets: Vec<&str> =
                TargetTriple::all().iter().map(|t| t.as_str()).collect();
            assert_eq!(target_values, expected_targets);

            let mimoid_link_opt = options
                .iter()
                .find(|o| o.get("long").and_then(JsonValue::as_str) == Some("mimoid-link"))
                .expect("compile options must include --mimoid-link");
            assert_eq!(
                mimoid_link_opt.get("env").and_then(JsonValue::as_str),
                Some("MIMOID_LINK_BIN")
            );
        }
    }
}

#[test]
fn adr0138_i4_help_unknown_subcommand_fails_with_nonzero_exit() {
    for args in [
        &["help", "unknown-cmd"][..],
        &["help", "unknown-cmd", "--ai"][..],
        &["help", "compile", "extra", "--ai"][..],
    ] {
        let out = run_mimoid(args);
        assert!(!out.status.success(), "expected non-zero exit for {args:?}");
        assert!(
            out.stdout.is_empty(),
            "expected empty stdout for {args:?}, got: {}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(
            !out.stderr.is_empty(),
            "expected non-empty stderr for {args:?}"
        );
    }
}

#[test]
fn adr0138_i5_a1_legacy_help_flags_remain_human_readable() {
    for args in [
        &["--help"][..],
        &["-h"][..],
        &["compile", "--help"][..],
        &["link", "--help"][..],
        &["lower-emet", "--help"][..],
    ] {
        let out = run_mimoid(args);
        assert!(
            out.status.success(),
            "expected exit 0 for {args:?}, stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8(out.stdout).expect("UTF-8");
        assert!(
            stdout.contains("Usage:") || stdout.contains("usage:"),
            "expected human-readable usage for {args:?}, got:\n{stdout}"
        );
        if args == ["compile", "--help"] {
            for target in TargetTriple::all() {
                assert!(
                    stdout.contains(target.as_str()),
                    "compile --help missing target '{}':\n{stdout}",
                    target.as_str()
                );
            }
        }
    }

    for args in [&["--version"][..], &["-V"][..]] {
        let out = run_mimoid(args);
        assert!(out.status.success(), "expected exit 0 for {args:?}");
        let stdout = String::from_utf8(out.stdout).expect("UTF-8");
        assert!(
            stdout.starts_with("mimoid "),
            "expected 'mimoid <version>' for {args:?}, got:\n{stdout}"
        );
    }
}
