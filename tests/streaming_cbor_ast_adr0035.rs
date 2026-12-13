#[cfg(feature = "emet-frontend")]
use std::process::Output;
use std::process::{Command, Stdio};

#[cfg(feature = "emet-frontend")]
use mimoid::json::{JsonValue, parse_json};
#[cfg(feature = "emet-frontend")]
use std::fs;
#[cfg(feature = "emet-frontend")]
use std::io::Write;
#[cfg(feature = "emet-frontend")]
use std::path::PathBuf;
#[cfg(feature = "emet-frontend")]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(feature = "emet-frontend")]
const EMPTY_AST: &[u8] = b"\xa1\x65decls\x80";

fn mimoid() -> Command {
    Command::new(env!("CARGO_BIN_EXE_mimoid"))
}

#[cfg(feature = "emet-frontend")]
fn assert_success(output: Output) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(feature = "emet-frontend")]
const AST: &str = r#"{"decls":[
    {"kind":"sig","name":"main","pub":true,"ty":{"kind":"con","mod":null,"name":"Int","args":[]}},
    {"kind":"eq","name":"main","pats":[],"rhs":{"kind":"plain","expr":{"kind":"num","val":-257}}}
],"extra":"あé"}"#;

#[cfg(feature = "emet-frontend")]
struct Scratch(PathBuf);

#[cfg(feature = "emet-frontend")]
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "mimoid-adr0035-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let dir = std::env::temp_dir().join(name);
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn command(&self) -> Command {
        let mut command = mimoid();
        command.current_dir(&self.0);
        command
    }
}

#[cfg(feature = "emet-frontend")]
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(feature = "emet-frontend")]
fn run(command: &mut Command, input: Option<&[u8]>) -> Output {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().unwrap();
    if let Some(input) = input {
        child.stdin.take().unwrap().write_all(input).unwrap();
    }
    child.wait_with_output().unwrap()
}

#[cfg(feature = "emet-frontend")]
fn write_head(major: u8, value: u64, dst: &mut Vec<u8>) {
    let major = major << 5;
    match value {
        0..=23 => dst.push(major | value as u8),
        24..=255 => dst.extend_from_slice(&[major | 24, value as u8]),
        _ => {
            dst.push(major | 25);
            dst.extend_from_slice(&u16::try_from(value).unwrap().to_be_bytes());
        }
    }
}

#[cfg(feature = "emet-frontend")]
fn encode_text(text: &str, indefinite: bool, dst: &mut Vec<u8>) {
    if indefinite {
        dst.push(0x7f);
        for ch in text.chars() {
            let mut bytes = [0; 4];
            let chunk = ch.encode_utf8(&mut bytes);
            write_head(3, chunk.len() as u64, dst);
            dst.extend_from_slice(chunk.as_bytes());
        }
        dst.push(0xff);
    } else {
        write_head(3, text.len() as u64, dst);
        dst.extend_from_slice(text.as_bytes());
    }
}

#[cfg(feature = "emet-frontend")]
fn encode_value(value: &JsonValue, indefinite: bool, dst: &mut Vec<u8>) {
    match value {
        JsonValue::Null => dst.push(0xf6),
        JsonValue::Bool(value) => dst.push(if *value { 0xf5 } else { 0xf4 }),
        JsonValue::Num(n) => {
            let number: i64 = n.parse().unwrap();
            if number < 0 {
                write_head(1, (-1 - number) as u64, dst);
            } else {
                write_head(0, number as u64, dst);
            }
        }
        JsonValue::Str(text) => encode_text(text, indefinite, dst),
        JsonValue::Array(items) => {
            if indefinite {
                dst.push(0x9f);
            } else {
                write_head(4, items.len() as u64, dst);
            }
            for item in items {
                encode_value(item, indefinite, dst);
            }
            if indefinite {
                dst.push(0xff);
            }
        }
        JsonValue::Object(fields) => {
            if indefinite {
                dst.push(0xbf);
            } else {
                write_head(5, fields.len() as u64, dst);
            }
            for (key, value) in fields {
                encode_text(key, indefinite, dst);
                encode_value(value, indefinite, dst);
            }
            if indefinite {
                dst.push(0xff);
            }
        }
    }
}

#[cfg(feature = "emet-frontend")]
fn ast_cbor(indefinite: bool) -> Vec<u8> {
    let mut result = Vec::new();
    encode_value(&parse_json(AST).unwrap(), indefinite, &mut result);
    result
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0035_i1_i2_cbor_fragments_match_json() {
    use mimoid::{CompileOptions, ast, compile_ast_cbor, compile_ast_json};
    use std::io::BufReader;

    let opts = CompileOptions {
        enable_profiling: true,
        ..CompileOptions::default()
    };
    let expected_module = ast::parse_module_json(AST).unwrap();
    let expected = compile_ast_json(AST, &opts).unwrap();
    for indefinite in [false, true] {
        let cbor = ast_cbor(indefinite);
        for capacity in [1, 2, 8, 8192] {
            let input = || BufReader::with_capacity(capacity, cbor.as_slice());
            assert_eq!(ast::parse_module_cbor(input()).unwrap(), expected_module);
            let compiled = compile_ast_cbor(input(), &opts).unwrap();
            assert_eq!(compiled.artifact, expected.artifact);
            assert_eq!(compiled.mcore_ir, expected.mcore_ir);
            assert_eq!(compiled.mssa_ir, expected.mssa_ir);
            assert!(compiled.profile.is_some());
        }
    }

    let mut deepest = b"\xa2\x65decls\x80\x65depth".to_vec();
    deepest.extend(std::iter::repeat_n(0x81, mimoid::json::JSON_MAX_DEPTH - 1));
    deepest.push(0x00);
    assert!(ast::parse_module_cbor(deepest.as_slice()).is_ok());
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0035_i3_invalid_stream_preserves_output() {
    let scratch = Scratch::new();
    let mut trailing = EMPTY_AST.to_vec();
    trailing.push(0x00);
    let mut too_deep = b"\xa2\x65decls\x80\x65depth".to_vec();
    too_deep.extend(std::iter::repeat_n(0x81, mimoid::json::JSON_MAX_DEPTH));
    too_deep.push(0x00);

    let invalid: &[&[u8]] = &[
        b"",
        b"\xa1\x65decl",
        &trailing,
        b"\xa2\x65decls\x80\x65decls\x80",
        b"\xa2\x65decls\x80\x61x\x61\xff",
        b"\xa2\x65decls\x80\x61x\x7f\x61\xc3\x61\xa9\xff",
        b"\xbf\x65decls\xff",
        b"\xa1\x65decls\x5b\xff\xff\xff\xff\xff\xff\xff\xff",
        b"\xa1\x65decls\x9b\xff\xff\xff\xff\xff\xff\xff\xff",
        b"\xa2\x65decls\x80\x61x\x7b\xff\xff\xff\xff\xff\xff\xff\xff",
        b"\x81\x00",
        &too_deep,
    ];

    for entry in ["compile", "lower-emet"] {
        for input in invalid {
            fs::write(scratch.0.join("existing"), b"sentinel").unwrap();
            let output = run(
                scratch.command().args([
                    entry,
                    "-",
                    "--input-format",
                    "ast-cbor",
                    "-o",
                    "existing",
                ]),
                Some(input),
            );
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(output.status.code(), Some(1), "{input:02x?}: {stderr}");
            assert!(stderr.contains("byte "), "{input:02x?}: {stderr}");
            assert_eq!(fs::read(scratch.0.join("existing")).unwrap(), b"sentinel");
        }
    }
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0035_i3_cbor_errors_distinguish_wire_syntax_and_ast_shape() {
    use mimoid::ast::parse_module_cbor;
    use std::io::Cursor;

    let mut invalid_head = Cursor::new(b"\xc0remaining");
    let error = parse_module_cbor(&mut invalid_head).unwrap_err();
    assert!(
        error.message.starts_with("CBOR parse error at byte 0:"),
        "{error}"
    );
    assert_eq!(invalid_head.position(), 1);

    let error = parse_module_cbor(b"\x81\x00".as_slice()).unwrap_err();
    assert!(
        error
            .message
            .starts_with("invalid Emet AST in CBOR item at byte 0:"),
        "{error}"
    );
}

#[cfg(all(unix, feature = "emet-frontend"))]
#[test]
fn adr0035_i1_a1_cbor_imports_use_existing_json_parser() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = Scratch::new();
    let root = AST
        .replacen(
            r#""decls":["#,
            r#""decls":[{"kind":"import","path":"dep.emet"},"#,
            1,
        )
        .replace(
            r#"{"kind":"num","val":-257}"#,
            r#"{"kind":"var","name":"helper"}"#,
        );
    fs::write(scratch.0.join("main.json"), &root).unwrap();
    fs::write(scratch.0.join("main.emet"), b"").unwrap();
    fs::write(
        scratch.0.join("dep.emet"),
        AST.replace(r#""main""#, r#""helper""#),
    )
    .unwrap();
    let parser = scratch.0.join("parse-emet");
    fs::write(&parser, b"#!/bin/sh\ncat \"$1\"\n").unwrap();
    fs::set_permissions(parser, fs::Permissions::from_mode(0o755)).unwrap();

    let mut input = Vec::new();
    encode_value(&parse_json(&root).unwrap(), false, &mut input);
    for entry in ["compile", "lower-emet"] {
        let options = ["--source", "main.emet", "--parser", "./parse-emet"];
        assert_success(run(
            scratch
                .command()
                .args([entry, "main.json", "-o", "json.out"])
                .args(options),
            None,
        ));
        assert_success(run(
            scratch
                .command()
                .args([entry, "-", "--input-format", "ast-cbor", "-o", "cbor.out"])
                .args(options),
            Some(&input),
        ));
        assert_eq!(
            fs::read(scratch.0.join("json.out")).unwrap(),
            fs::read(scratch.0.join("cbor.out")).unwrap()
        );
    }
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0035_a1_cli_cbor_stdin_and_file_match_json() {
    let scratch = Scratch::new();
    fs::write(scratch.0.join("main.json"), AST).unwrap();
    fs::write(scratch.0.join("main.cbor"), ast_cbor(false)).unwrap();
    let streamed = ast_cbor(true);
    for entry in ["compile", "lower-emet"] {
        assert_success(run(
            scratch
                .command()
                .args([entry, "main.json", "-o", "json.out"]),
            None,
        ));
        assert_success(run(
            scratch.command().args([
                entry,
                "main.cbor",
                "--input-format",
                "ast-cbor",
                "-o",
                "file.out",
            ]),
            None,
        ));
        assert_success(run(
            scratch
                .command()
                .args([entry, "-", "--input-format", "ast-cbor", "-o", "stream.out"]),
            Some(&streamed),
        ));
        let expected = fs::read(scratch.0.join("json.out")).unwrap();
        assert_eq!(fs::read(scratch.0.join("file.out")).unwrap(), expected);
        assert_eq!(fs::read(scratch.0.join("stream.out")).unwrap(), expected);
    }
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0035_i4_existing_input_formats_remain_available() {
    let scratch = Scratch::new();
    fs::write(scratch.0.join("main.json"), AST).unwrap();
    assert_success(run(
        scratch
            .command()
            .args(["lower-emet", "main.json", "-o", "main.mcore"]),
        None,
    ));
    for (format, input) in [("ast", "main.json"), ("mcore-ir", "main.mcore")] {
        assert_success(run(
            scratch
                .command()
                .args(["compile", input, "--input-format", format, "-o", format]),
            None,
        ));
    }
    assert_eq!(
        fs::read(scratch.0.join("ast")).unwrap(),
        fs::read(scratch.0.join("mcore-ir")).unwrap()
    );

    let output = run(
        scratch.command().args([
            "compile",
            "-",
            "--input-format",
            "ast-cbor",
            "--link-mcor",
            "main.mcore",
            "-o",
            "conflict",
        ]),
        Some(EMPTY_AST),
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--link-mcor"));
    assert!(!scratch.0.join("conflict").exists());
}

#[cfg(not(feature = "emet-frontend"))]
#[test]
fn adr0035_i4_existing_input_formats_remain_available() {
    for entry in ["compile", "lower-emet"] {
        let output = mimoid()
            .args([entry, "-", "--input-format", "ast-cbor", "-o", "-"])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("requires the 'emet-frontend' feature"),
            "{stderr}"
        );
    }
}

#[cfg(feature = "emet-frontend")]
#[test]
fn adr0035_a2_wasip1_and_native_match() {
    let Some(wasm) = std::env::var_os("MIMOID_TEST_WASIP1_BIN") else {
        return;
    };
    let wasm = fs::canonicalize(wasm).unwrap();
    let scratch = Scratch::new();
    let input = ast_cbor(true);
    for entry in ["compile", "lower-emet"] {
        let mut wasi = Command::new("wasmtime");
        wasi.arg("run")
            .arg("--dir")
            .arg(format!("{}::/work", scratch.0.display()))
            .arg(&wasm)
            .args([
                entry,
                "-",
                "--input-format",
                "ast-cbor",
                "-o",
                "/work/wasi.out",
            ]);
        assert_success(run(&mut wasi, Some(&input)));
        assert_success(run(
            scratch
                .command()
                .args([entry, "-", "--input-format", "ast-cbor", "-o", "native.out"]),
            Some(&input),
        ));
        assert_eq!(
            fs::read(scratch.0.join("native.out")).unwrap(),
            fs::read(scratch.0.join("wasi.out")).unwrap()
        );
    }
}
