use mimoid::{CompileOptions, TailCallMode, TargetTriple, compile_ast_json};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
fn run_native_darwin(artifact: &[u8], tag: &str) -> String {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    let path = std::env::temp_dir().join(format!(
        "mimoid_adr0004_{}_{}_{}",
        tag,
        std::process::id(),
        artifact.len()
    ));
    fs::write(&path, artifact).expect("write darwin binary");
    let mut perms = fs::metadata(&path).expect("stat").permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&path, perms).expect("chmod +x");

    let out = Command::new(&path).output().expect("execute darwin binary");
    let _ = fs::remove_file(&path);
    assert!(
        out.status.success(),
        "darwin binary failed ({tag}): status={:?} stderr={}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn run_node_wasm_if_available(wasm: &[u8], expr: &str, expected: i64) {
    use std::fs;
    use std::process::Command;

    if Command::new("node")
        .arg("--version")
        .output()
        .is_err_and(|_| true)
    {
        return;
    }
    let path = std::env::temp_dir().join(format!(
        "mimoid_adr0004_node_{}_{}.wasm",
        std::process::id(),
        wasm.len()
    ));
    fs::write(&path, wasm).expect("write temp wasm");
    let script = format!(
        "const fs=require('fs');const b=fs.readFileSync(process.argv[1]);\
         if(!WebAssembly.validate(b))throw new Error('invalid wasm');\
         WebAssembly.instantiate(b).then(({{instance}})=>{{const r=instance.exports.{expr};\
         if(r!=={expected}n)throw new Error('got '+r+' expected {expected}');}});"
    );
    let out = Command::new("node")
        .arg("-e")
        .arg(&script)
        .arg(&path)
        .output()
        .expect("run node");
    let _ = fs::remove_file(&path);
    assert!(
        out.status.success(),
        "node wasm execution failed: stderr={}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn self_tail_sum_json() -> &'static str {
    r#"{
      "decls": [
        {
          "kind": "sig", "pub": true, "name": "sum_acc", "constraints": [],
          "ty": {"kind": "fun", "from": {"kind": "con", "name": "Int", "args": []}, "row": null,
                 "to": {"kind": "fun", "from": {"kind": "con", "name": "Int", "args": []}, "row": null,
                        "to": {"kind": "con", "name": "Int", "args": []}}}
        },
        {
          "kind": "eq", "name": "sum_acc",
          "pats": [{"kind": "var", "name": "n"}, {"kind": "var", "name": "acc"}],
          "rhs": {"kind": "plain", "expr": {
            "kind": "ternary",
            "cond": {"kind": "bin", "op": "<=", "left": {"kind": "var", "mod": null, "name": "n"}, "right": {"kind": "num", "val": "0"}},
            "then": {"kind": "var", "mod": null, "name": "acc"},
            "else": {"kind": "app", "fn": {"kind": "var", "mod": null, "name": "sum_acc"}, "args": [
              {"kind": "bin", "op": "-", "left": {"kind": "var", "mod": null, "name": "n"}, "right": {"kind": "num", "val": "1"}},
              {"kind": "bin", "op": "+", "left": {"kind": "var", "mod": null, "name": "acc"}, "right": {"kind": "var", "mod": null, "name": "n"}}
            ]}
          }}, "wheres": []
        },
        {
          "kind": "sig", "pub": true, "name": "main", "constraints": [],
          "ty": {"kind": "con", "name": "Int", "args": []}
        },
        {
          "kind": "eq", "name": "main", "pats": [],
          "rhs": {"kind": "plain", "expr": {
            "kind": "app", "fn": {"kind": "var", "mod": null, "name": "sum_acc"},
            "args": [{"kind": "num", "val": "100000"}, {"kind": "num", "val": "0"}]
          }}, "wheres": []
        }
      ]
    }"#
}

fn non_tail_sum_json(n: i64) -> String {
    format!(
        r#"{{
      "decls": [
        {{
          "kind": "sig", "pub": true, "name": "sum_n", "constraints": [],
          "ty": {{"kind": "fun", "from": {{"kind": "con", "name": "Int", "args": []}}, "row": null,
                 "to": {{"kind": "con", "name": "Int", "args": []}}}}
        }},
        {{
          "kind": "eq", "name": "sum_n",
          "pats": [{{"kind": "var", "name": "n"}}],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "<=", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "0"}}}},
            "then": {{"kind": "num", "val": "0"}},
            "else": {{"kind": "bin", "op": "+",
              "left": {{"kind": "var", "mod": null, "name": "n"}},
              "right": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "sum_n"}}, "args": [
                {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}}
              ]}}
            }}
          }}}}, "wheres": []
        }},
        {{
          "kind": "sig", "pub": true, "name": "main", "constraints": [],
          "ty": {{"kind": "con", "name": "Int", "args": []}}
        }},
        {{
          "kind": "eq", "name": "main", "pats": [],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "app", "fn": {{"kind": "var", "mod": null, "name": "sum_n"}},
            "args": [{{"kind": "num", "val": "{n}"}}]
          }}}}, "wheres": []
        }}
      ]
    }}"#
    )
}

fn tree_fib_json(n: i64) -> String {
    format!(
        r#"{{
      "decls": [
        {{
          "kind": "sig", "pub": true, "name": "fib", "constraints": [],
          "ty": {{"kind": "fun", "from": {{"kind": "con", "name": "Int", "args": []}}, "row": null,
                 "to": {{"kind": "con", "name": "Int", "args": []}}}}
        }},
        {{
          "kind": "eq", "name": "fib",
          "pats": [{{"kind": "var", "name": "n"}}],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "<=", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}},
            "then": {{"kind": "var", "mod": null, "name": "n"}},
            "else": {{"kind": "bin", "op": "+",
              "left": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "fib"}}, "args": [
                {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}}
              ]}},
              "right": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "fib"}}, "args": [
                {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "2"}}}}
              ]}}
            }}
          }}}}, "wheres": []
        }},
        {{
          "kind": "sig", "pub": true, "name": "main", "constraints": [],
          "ty": {{"kind": "con", "name": "Int", "args": []}}
        }},
        {{
          "kind": "eq", "name": "main", "pats": [],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "app", "fn": {{"kind": "var", "mod": null, "name": "fib"}},
            "args": [{{"kind": "num", "val": "{n}"}}]
          }}}}, "wheres": []
        }}
      ]
    }}"#
    )
}

fn mutual_non_tail_json(n: i64) -> String {
    format!(
        r#"{{
      "decls": [
        {{
          "kind": "eq", "name": "f_nt",
          "pats": [{{"kind": "var", "name": "n"}}],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "<=", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "0"}}}},
            "then": {{"kind": "num", "val": "0"}},
            "else": {{"kind": "bin", "op": "+",
              "left": {{"kind": "num", "val": "1"}},
              "right": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "g_nt"}}, "args": [
                {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}}
              ]}}
            }}
          }}}}, "wheres": []
        }},
        {{
          "kind": "eq", "name": "g_nt",
          "pats": [{{"kind": "var", "name": "n"}}],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "<=", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "0"}}}},
            "then": {{"kind": "num", "val": "0"}},
            "else": {{"kind": "bin", "op": "+",
              "left": {{"kind": "num", "val": "2"}},
              "right": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "f_nt"}}, "args": [
                {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}}
              ]}}
            }}
          }}}}, "wheres": []
        }},
        {{
          "kind": "sig", "pub": true, "name": "main", "constraints": [],
          "ty": {{"kind": "con", "name": "Int", "args": []}}
        }},
        {{
          "kind": "eq", "name": "main", "pats": [],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "app", "fn": {{"kind": "var", "mod": null, "name": "f_nt"}},
            "args": [{{"kind": "num", "val": "{n}"}}]
          }}}}, "wheres": []
        }}
      ]
    }}"#
    )
}

fn mutual_tail_even_odd_json(n: i64) -> String {
    format!(
        r#"{{
      "decls": [
        {{
          "kind": "sig", "pub": true, "name": "is_even", "constraints": [],
          "ty": {{"kind": "fun", "from": {{"kind": "con", "name": "Int", "args": []}}, "row": null,
                 "to": {{"kind": "con", "name": "Int", "args": []}}}}
        }},
        {{
          "kind": "eq", "name": "is_even", "pats": [{{"kind": "var", "name": "n"}}],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "==", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "0"}}}},
            "then": {{"kind": "num", "val": "1"}},
            "else": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "is_odd"}}, "args": [
              {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}}
            ]}}
          }}}}, "wheres": []
        }},
        {{
          "kind": "eq", "name": "is_odd", "pats": [{{"kind": "var", "name": "n"}}],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "==", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "0"}}}},
            "then": {{"kind": "num", "val": "0"}},
            "else": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "is_even"}}, "args": [
              {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}}
            ]}}
          }}}}, "wheres": []
        }},
        {{
          "kind": "sig", "pub": true, "name": "main", "constraints": [],
          "ty": {{"kind": "con", "name": "Int", "args": []}}
        }},
        {{
          "kind": "eq", "name": "main", "pats": [],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "app", "fn": {{"kind": "var", "mod": null, "name": "is_even"}},
            "args": [{{"kind": "num", "val": "{n}"}}]
          }}}}, "wheres": []
        }}
      ]
    }}"#
    )
}

fn closure_tail_ping_pong_json(n: i64) -> String {
    format!(
        r#"{{
      "decls": [
        {{
          "kind": "eq", "name": "ping_c",
          "pats": [{{"kind": "var", "name": "other"}}, {{"kind": "var", "name": "n"}}],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "<=", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "0"}}}},
            "then": {{"kind": "num", "val": "42"}},
            "else": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "other"}}, "args": [
              {{"kind": "var", "mod": null, "name": "ping_c"}},
              {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}}
            ]}}
          }}}}, "wheres": []
        }},
        {{
          "kind": "eq", "name": "pong_c",
          "pats": [{{"kind": "var", "name": "other"}}, {{"kind": "var", "name": "n"}}],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "<=", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "0"}}}},
            "then": {{"kind": "num", "val": "42"}},
            "else": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "other"}}, "args": [
              {{"kind": "var", "mod": null, "name": "pong_c"}},
              {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}}
            ]}}
          }}}}, "wheres": []
        }},
        {{
          "kind": "sig", "pub": true, "name": "main", "constraints": [],
          "ty": {{"kind": "con", "name": "Int", "args": []}}
        }},
        {{
          "kind": "eq", "name": "main", "pats": [],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "app", "fn": {{"kind": "var", "mod": null, "name": "ping_c"}},
            "args": [
              {{"kind": "var", "mod": null, "name": "pong_c"}},
              {{"kind": "num", "val": "{n}"}}
            ]
          }}}}, "wheres": []
        }}
      ]
    }}"#
    )
}

fn many_arg_mutual_tail_json(n: i64) -> String {
    format!(
        r#"{{
      "decls": [
        {{
          "kind": "eq", "name": "mut_a",
          "pats": [
            {{"kind": "var", "name": "n"}}, {{"kind": "var", "name": "a1"}}, {{"kind": "var", "name": "a2"}},
            {{"kind": "var", "name": "a3"}}, {{"kind": "var", "name": "a4"}}, {{"kind": "var", "name": "a5"}},
            {{"kind": "var", "name": "a6"}}, {{"kind": "var", "name": "a7"}}, {{"kind": "var", "name": "a8"}},
            {{"kind": "var", "name": "a9"}}
          ],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "<=", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "0"}}}},
            "then": {{"kind": "var", "mod": null, "name": "a9"}},
            "else": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "mut_b"}}, "args": [
              {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}},
              {{"kind": "var", "mod": null, "name": "a1"}}, {{"kind": "var", "mod": null, "name": "a2"}},
              {{"kind": "var", "mod": null, "name": "a3"}}, {{"kind": "var", "mod": null, "name": "a4"}},
              {{"kind": "var", "mod": null, "name": "a5"}}, {{"kind": "var", "mod": null, "name": "a6"}},
              {{"kind": "var", "mod": null, "name": "a7"}}, {{"kind": "var", "mod": null, "name": "a8"}},
              {{"kind": "bin", "op": "+", "left": {{"kind": "var", "mod": null, "name": "a9"}}, "right": {{"kind": "num", "val": "1"}}}}
            ]}}
          }}}}, "wheres": []
        }},
        {{
          "kind": "eq", "name": "mut_b",
          "pats": [
            {{"kind": "var", "name": "n"}}, {{"kind": "var", "name": "a1"}}, {{"kind": "var", "name": "a2"}},
            {{"kind": "var", "name": "a3"}}, {{"kind": "var", "name": "a4"}}, {{"kind": "var", "name": "a5"}},
            {{"kind": "var", "name": "a6"}}, {{"kind": "var", "name": "a7"}}, {{"kind": "var", "name": "a8"}},
            {{"kind": "var", "name": "a9"}}
          ],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "<=", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "0"}}}},
            "then": {{"kind": "var", "mod": null, "name": "a9"}},
            "else": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "mut_a"}}, "args": [
              {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}},
              {{"kind": "var", "mod": null, "name": "a1"}}, {{"kind": "var", "mod": null, "name": "a2"}},
              {{"kind": "var", "mod": null, "name": "a3"}}, {{"kind": "var", "mod": null, "name": "a4"}},
              {{"kind": "var", "mod": null, "name": "a5"}}, {{"kind": "var", "mod": null, "name": "a6"}},
              {{"kind": "var", "mod": null, "name": "a7"}}, {{"kind": "var", "mod": null, "name": "a8"}},
              {{"kind": "bin", "op": "+", "left": {{"kind": "var", "mod": null, "name": "a9"}}, "right": {{"kind": "num", "val": "2"}}}}
            ]}}
          }}}}, "wheres": []
        }},
        {{
          "kind": "sig", "pub": true, "name": "main", "constraints": [],
          "ty": {{"kind": "con", "name": "Int", "args": []}}
        }},
        {{
          "kind": "eq", "name": "main", "pats": [],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "app", "fn": {{"kind": "var", "mod": null, "name": "mut_a"}},
            "args": [
              {{"kind": "num", "val": "{n}"}}, {{"kind": "num", "val": "1"}}, {{"kind": "num", "val": "2"}},
              {{"kind": "num", "val": "3"}}, {{"kind": "num", "val": "4"}}, {{"kind": "num", "val": "5"}},
              {{"kind": "num", "val": "6"}}, {{"kind": "num", "val": "7"}}, {{"kind": "num", "val": "8"}},
              {{"kind": "num", "val": "0"}}
            ]
          }}}}, "wheres": []
        }}
      ]
    }}"#
    )
}

fn mixed_value_and_cps_closures_json(n: i64) -> String {
    format!(
        r#"{{
      "decls": [
        {{
          "kind": "eq", "name": "add2",
          "pats": [{{"kind": "var", "name": "a"}}, {{"kind": "var", "name": "b"}}],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "bin", "op": "+", "left": {{"kind": "var", "mod": null, "name": "a"}}, "right": {{"kind": "var", "mod": null, "name": "b"}}
          }}}}, "wheres": []
        }},
        {{
          "kind": "eq", "name": "apply_fin",
          "pats": [{{"kind": "var", "name": "f"}}, {{"kind": "var", "name": "n"}}],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "<=", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "0"}}}},
            "then": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "f"}}, "args": [{{"kind": "num", "val": "32"}}]}},
            "else": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "apply_fin"}}, "args": [
              {{"kind": "var", "mod": null, "name": "f"}},
              {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "n"}}, "right": {{"kind": "num", "val": "1"}}}}
            ]}}
          }}}}, "wheres": []
        }},
        {{
          "kind": "eq", "name": "nt_step",
          "pats": [{{"kind": "var", "name": "k"}}],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "ternary",
            "cond": {{"kind": "bin", "op": "<=", "left": {{"kind": "var", "mod": null, "name": "k"}}, "right": {{"kind": "num", "val": "0"}}}},
            "then": {{"kind": "num", "val": "0"}},
            "else": {{"kind": "bin", "op": "+",
              "left": {{"kind": "num", "val": "1"}},
              "right": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "nt_step"}}, "args": [
                {{"kind": "bin", "op": "-", "left": {{"kind": "var", "mod": null, "name": "k"}}, "right": {{"kind": "num", "val": "1"}}}}
              ]}}
            }}
          }}}}, "wheres": []
        }},
        {{
          "kind": "sig", "pub": true, "name": "main", "constraints": [],
          "ty": {{"kind": "con", "name": "Int", "args": []}}
        }},
        {{
          "kind": "eq", "name": "main", "pats": [],
          "rhs": {{"kind": "plain", "expr": {{
            "kind": "bin", "op": "+",
            "left": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "apply_fin"}}, "args": [
              {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "add2"}}, "args": [{{"kind": "num", "val": "10"}}]}},
              {{"kind": "num", "val": "{n}"}}
            ]}},
            "right": {{"kind": "app", "fn": {{"kind": "var", "mod": null, "name": "nt_step"}}, "args": [{{"kind": "num", "val": "{n}"}}]}}
          }}}}, "wheres": []
        }}
      ]
    }}"#
    )
}

#[test]
fn adr0004_i1_self_tail_recursion_stays_loop_without_cps() {
    let json = self_tail_sum_json();
    let out = compile_ast_json(json, &CompileOptions::default()).expect("self tail sum compiles");
    assert_eq!(out.stats.cps_functions_converted, 0);
    assert_eq!(out.stats.trampolines_lowered, 0);
    assert!(out.stats.loops_lowered >= 1);
    run_node_wasm_if_available(&out.wasm, "main()", 5_000_050_000);
}

#[test]
fn adr0004_i1_non_tail_linear_tree_and_mutual_recursion_avoid_stack_overflow() {
    let sum_json = non_tail_sum_json(100_000);
    let out_sum =
        compile_ast_json(&sum_json, &CompileOptions::default()).expect("non-tail sum compiles");
    assert!(out_sum.stats.cps_functions_converted >= 1);
    assert!(out_sum.stats.trampolines_lowered >= 1);
    run_node_wasm_if_available(&out_sum.wasm, "main()", 5_000_050_000);

    let fib_json = tree_fib_json(20);
    let out_fib =
        compile_ast_json(&fib_json, &CompileOptions::default()).expect("tree fib compiles");
    assert!(out_fib.stats.cps_functions_converted >= 1);
    run_node_wasm_if_available(&out_fib.wasm, "main()", 6765);

    let mut_json = mutual_non_tail_json(50_000);
    let out_mut =
        compile_ast_json(&mut_json, &CompileOptions::default()).expect("mutual non-tail compiles");
    assert!(out_mut.stats.cps_functions_converted >= 2);
    run_node_wasm_if_available(&out_mut.wasm, "main()", 75_000);

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let darwin = compile_ast_json(
            &sum_json,
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                ..CompileOptions::default()
            },
        )
        .expect("darwin non-tail sum compiles");
        assert_eq!(
            run_native_darwin(&darwin.artifact, "non_tail_sum"),
            "5000050000\n"
        );
    }
}

#[test]
fn adr0004_i2_tail_apply_closure_runs_100k_via_trampoline() {
    let json = closure_tail_ping_pong_json(100_000);
    let out =
        compile_ast_json(&json, &CompileOptions::default()).expect("closure ping-pong compiles");
    assert!(
        out.mssa_ir.contains("TailApplyClosure") || out.stats.trampolines_lowered >= 1,
        "tail closure application must trigger trampoline lowering"
    );
    assert!(out.stats.trampolines_lowered >= 1);
    run_node_wasm_if_available(&out.wasm, "main()", 42);

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        let darwin = compile_ast_json(
            &json,
            &CompileOptions {
                target: TargetTriple::Aarch64AppleDarwin,
                ..CompileOptions::default()
            },
        )
        .expect("darwin closure ping-pong compiles");
        assert_eq!(
            run_native_darwin(&darwin.artifact, "closure_ping_pong"),
            "42\n"
        );
    }
}

#[test]
fn adr0004_i3_wasm_plain_call_mutual_tail_recursion_uses_trampoline() {
    let json = mutual_tail_even_odd_json(100_000);

    let default_out =
        compile_ast_json(&json, &CompileOptions::default()).expect("default wasm compiles");
    assert_eq!(default_out.stats.trampolines_lowered, 0);
    assert!(default_out.wasm.contains(&0x12));

    let plain_out = compile_ast_json(
        &json,
        &CompileOptions {
            tail_call_mode: TailCallMode::PlainCall,
            ..CompileOptions::default()
        },
    )
    .expect("plain-call wasm compiles");
    assert!(
        plain_out.stats.trampolines_lowered >= 2,
        "PlainCall mode must lower mutual TailCall to trampoline"
    );
    run_node_wasm_if_available(&plain_out.wasm, "main()", 1);
}

#[test]
fn adr0004_i4_native_many_args_mutual_tail_recursion_uses_trampoline() {
    let json = many_arg_mutual_tail_json(100_000);
    // 100,000 steps: 50,000 * 1 + 50,000 * 2 = 150,000
    let darwin = compile_ast_json(
        &json,
        &CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            ..CompileOptions::default()
        },
    )
    .expect("aarch64 10-arg compiles");
    assert!(darwin.stats.trampolines_lowered >= 2);

    let x64 = compile_ast_json(
        &json,
        &CompileOptions {
            target: TargetTriple::X86_64UnknownLinuxGnu,
            ..CompileOptions::default()
        },
    )
    .expect("x86_64 10-arg compiles");
    assert!(x64.stats.trampolines_lowered >= 2);

    // Confirm <= 6 args mutual recursion stays direct without trampoline on native targets.
    let small = mutual_tail_even_odd_json(100_000);
    let small_darwin = compile_ast_json(
        &small,
        &CompileOptions {
            target: TargetTriple::Aarch64AppleDarwin,
            ..CompileOptions::default()
        },
    )
    .expect("small darwin compiles");
    assert_eq!(small_darwin.stats.trampolines_lowered, 0);

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        assert_eq!(
            run_native_darwin(&darwin.artifact, "many_arg_mutual"),
            "150000\n"
        );
    }
}

#[test]
fn adr0004_i5_mixed_value_closures_and_trampolines_work_across_all_targets() {
    let json = mixed_value_and_cps_closures_json(5_000);
    for target in TargetTriple::all() {
        let emit = match target {
            TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => {
                mimoid::EmitKind::Obj
            }
            _ => mimoid::EmitKind::Auto,
        };
        let out = compile_ast_json(
            &json,
            &CompileOptions {
                target,
                emit,
                ..CompileOptions::default()
            },
        )
        .unwrap_or_else(|e| panic!("mixed closure test failed for {}: {e}", target.as_str()));
        assert!(!out.artifact.is_empty());
        if target == TargetTriple::Wasm32UnknownUnknown {
            // (10 + 32) + 5000 = 5042
            run_node_wasm_if_available(&out.wasm, "main()", 5_042);
        }
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        if target == TargetTriple::Aarch64AppleDarwin {
            assert_eq!(run_native_darwin(&out.artifact, "mixed_closures"), "5042\n");
        }
    }
}
