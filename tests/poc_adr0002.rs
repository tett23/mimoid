use mimoid::{CompileOptions, TailCallMode, compile_ast_json};

#[test]
fn adr0002_i1_empty_module_produces_valid_wasm_header() {
    let json = r#"{"decls":[]}"#;
    let out = compile_ast_json(json, &CompileOptions::default())
        .expect("empty module should compile to minimal wasm");
    assert!(
        out.wasm.starts_with(b"\0asm\x01\x00\x00\x00"),
        "wasm must begin with magic header and version 1"
    );
}

#[test]
fn adr0002_i1_invalid_json_returns_structured_error() {
    let err = compile_ast_json("{not valid json", &CompileOptions::default())
        .expect_err("invalid JSON must return Err without panicking");
    assert!(!err.to_string().is_empty());
}

#[test]
fn adr0002_i2_typeclass_monomorphization_eliminates_dictionary() {
    let json = r#"{
      "decls": [
        {
          "kind": "class",
          "pub": false,
          "name": "Eq",
          "params": [{"name": "a", "ty": null}],
          "methods": [
            {
              "name": "eq",
              "ty": {
                "kind": "fun",
                "from": {"kind": "var", "name": "a"},
                "row": null,
                "to": {
                  "kind": "fun",
                  "from": {"kind": "var", "name": "a"},
                  "row": null,
                  "to": {"kind": "con", "name": "Bool", "args": []}
                }
              }
            }
          ]
        },
        {
          "kind": "instance",
          "class": "Eq",
          "args": [{"kind": "con", "name": "Int", "args": []}],
          "constraints": [],
          "methods": [
            {
              "name": "eq",
              "pats": [{"kind": "var", "name": "x"}, {"kind": "var", "name": "y"}],
              "rhs": {
                "kind": "plain",
                "expr": {
                  "kind": "bin",
                  "op": "==",
                  "left": {"kind": "var", "mod": null, "name": "x"},
                  "right": {"kind": "var", "mod": null, "name": "y"}
                }
              },
              "wheres": []
            }
          ]
        },
        {
          "kind": "sig",
          "pub": false,
          "name": "same",
          "constraints": [{"class": "Eq", "args": [{"kind": "var", "name": "a"}]}],
          "row": null,
          "ty": {
            "kind": "fun",
            "from": {"kind": "var", "name": "a"},
            "row": null,
            "to": {
              "kind": "fun",
              "from": {"kind": "var", "name": "a"},
              "row": null,
              "to": {"kind": "con", "name": "Bool", "args": []}
            }
          }
        },
        {
          "kind": "eq",
          "name": "same",
          "pats": [{"kind": "var", "name": "x"}, {"kind": "var", "name": "y"}],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "app",
              "fn": {"kind": "var", "mod": null, "name": "eq"},
              "args": [
                {"kind": "var", "mod": null, "name": "x"},
                {"kind": "var", "mod": null, "name": "y"}
              ]
            }
          },
          "wheres": []
        },
        {
          "kind": "eq",
          "name": "main",
          "pats": [],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "ternary",
              "cond": {
                "kind": "app",
                "fn": {"kind": "var", "mod": null, "name": "same"},
                "args": [
                  {"kind": "num", "val": "7"},
                  {"kind": "num", "val": "7"}
                ]
              },
              "then": {"kind": "num", "val": "1"},
              "else": {"kind": "num", "val": "0"}
            }
          },
          "wheres": []
        }
      ]
    }"#;
    let out = compile_ast_json(json, &CompileOptions::default()).expect("typeclass test compiles");
    assert!(out.wasm.starts_with(b"\0asm\x01\x00\x00\x00"));
    assert!(
        out.stats.dicts_eliminated >= 1,
        "dictionary passing must be specialized away"
    );
}

#[test]
fn adr0002_i3_dependent_type_erasure_and_branch_elimination() {
    let json = r#"{
      "decls": [
        {
          "kind": "sig",
          "pub": true,
          "name": "safe_pos",
          "constraints": [],
          "row": null,
          "ty": {
            "kind": "pi",
            "name": "n",
            "param_ty": {
              "kind": "refine",
              "name": "n",
              "base": {"kind": "con", "name": "Int", "args": []},
              "pred": {
                "kind": "bin",
                "op": ">",
                "left": {"kind": "var", "mod": null, "name": "n"},
                "right": {"kind": "num", "val": "0"}
              }
            },
            "ret_ty": {"kind": "con", "name": "Int", "args": []}
          }
        },
        {
          "kind": "eq",
          "name": "safe_pos",
          "pats": [{"kind": "var", "name": "n"}],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "ternary",
              "cond": {
                "kind": "bin",
                "op": ">",
                "left": {"kind": "var", "mod": null, "name": "n"},
                "right": {"kind": "num", "val": "0"}
              },
              "then": {"kind": "var", "mod": null, "name": "n"},
              "else": {"kind": "num", "val": "-1"}
            }
          },
          "wheres": []
        }
      ]
    }"#;
    let out =
        compile_ast_json(json, &CompileOptions::default()).expect("dependent refinement compiles");
    assert!(
        out.stats.branches_eliminated >= 1,
        "redundant bounds branch implied by dependent refinement must be eliminated"
    );
}

#[test]
fn adr0002_i4_tail_resumptive_and_general_algebraic_effects() {
    let json = r#"{
      "decls": [
        {
          "kind": "effect",
          "pub": false,
          "name": "State",
          "params": [{"name": "s", "ty": null}],
          "ops": [
            {
              "name": "get",
              "ty": {
                "kind": "fun",
                "from": {"kind": "con", "name": "Unit", "args": []},
                "row": null,
                "to": {"kind": "var", "name": "s"}
              }
            },
            {
              "name": "put",
              "ty": {
                "kind": "fun",
                "from": {"kind": "var", "name": "s"},
                "row": null,
                "to": {"kind": "con", "name": "Unit", "args": []}
              }
            }
          ]
        },
        {
          "kind": "eq",
          "name": "main",
          "pats": [],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "handle",
              "body": {
                "kind": "bin",
                "op": "+",
                "left": {
                  "kind": "perform",
                  "eff": "State",
                  "op": "get",
                  "args": []
                },
                "right": {"kind": "num", "val": "1"}
              },
              "handlers": [
                {
                  "op": "get",
                  "pats": [],
                  "body": {
                    "kind": "resume",
                    "arg": {"kind": "num", "val": "41"}
                  }
                }
              ],
              "ret": null
            }
          },
          "wheres": []
        }
      ]
    }"#;
    let out = compile_ast_json(json, &CompileOptions::default())
        .expect("tail-resumptive effect compiles");
    assert!(
        out.stats.tail_resumptive_handlers >= 1,
        "tail-resumptive handler must be lowered without continuation capture"
    );
}

#[test]
fn adr0002_i5_mutual_tail_recursion_emits_return_call() {
    let json = r#"{
      "decls": [
        {
          "kind": "eq",
          "name": "is_even",
          "pats": [{"kind": "var", "name": "n"}],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "ternary",
              "cond": {
                "kind": "bin",
                "op": "==",
                "left": {"kind": "var", "mod": null, "name": "n"},
                "right": {"kind": "num", "val": "0"}
              },
              "then": {"kind": "num", "val": "1"},
              "else": {
                "kind": "app",
                "fn": {"kind": "var", "mod": null, "name": "is_odd"},
                "args": [
                  {
                    "kind": "bin",
                    "op": "-",
                    "left": {"kind": "var", "mod": null, "name": "n"},
                    "right": {"kind": "num", "val": "1"}
                  }
                ]
              }
            }
          },
          "wheres": []
        },
        {
          "kind": "eq",
          "name": "is_odd",
          "pats": [{"kind": "var", "name": "n"}],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "ternary",
              "cond": {
                "kind": "bin",
                "op": "==",
                "left": {"kind": "var", "mod": null, "name": "n"},
                "right": {"kind": "num", "val": "0"}
              },
              "then": {"kind": "num", "val": "0"},
              "else": {
                "kind": "app",
                "fn": {"kind": "var", "mod": null, "name": "is_even"},
                "args": [
                  {
                    "kind": "bin",
                    "op": "-",
                    "left": {"kind": "var", "mod": null, "name": "n"},
                    "right": {"kind": "num", "val": "1"}
                  }
                ]
              }
            }
          },
          "wheres": []
        }
      ]
    }"#;
    let opts = CompileOptions {
        tail_call_mode: TailCallMode::ReturnCall,
        optimize: true,
        ..CompileOptions::default()
    };
    let out = compile_ast_json(json, &opts).expect("mutual tail recursion compiles");
    assert!(
        out.stats.tail_calls_emitted >= 2,
        "mutual recursion must emit return_call instructions"
    );
    assert!(
        out.wasm.contains(&0x12),
        "wasm binary must contain return_call opcode 0x12"
    );
}

#[test]
fn adr0002_i6_perceus_reuse_alloc_on_adt_reconstruction() {
    let json = r#"{
      "decls": [
        {
          "kind": "data",
          "pub": false,
          "name": "Boxed",
          "params": [],
          "ctors": [
            {"name": "Wrap", "fields": [{"name": null, "ty": {"kind": "con", "name": "Int", "args": []}}], "ret": null}
          ]
        },
        {
          "kind": "eq",
          "name": "inc_box",
          "pats": [{"kind": "var", "name": "b"}],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "case",
              "scrutinee": {"kind": "var", "mod": null, "name": "b"},
              "alts": [
                {
                  "pat": {"kind": "con", "name": "Wrap", "args": [{"kind": "var", "name": "x"}]},
                  "rhs": {
                    "kind": "plain",
                    "expr": {
                      "kind": "app",
                      "fn": {"kind": "con", "mod": null, "name": "Wrap"},
                      "args": [
                        {
                          "kind": "bin",
                          "op": "+",
                          "left": {"kind": "var", "mod": null, "name": "x"},
                          "right": {"kind": "num", "val": "1"}
                        }
                      ]
                    }
                  },
                  "wheres": []
                }
              ]
            }
          },
          "wheres": []
        }
      ]
    }"#;
    let out = compile_ast_json(json, &CompileOptions::default()).expect("ADT reuse compiles");
    assert!(
        out.stats.reuse_allocs >= 1,
        "unique ADT reconstruction must lower to alloc_reuse"
    );
}

#[test]
fn adr0002_i5_self_tail_recursion_lowers_to_loop() {
    let json = r#"{
      "decls": [
        {
          "kind": "eq",
          "name": "sum_down",
          "pats": [{"kind": "var", "name": "n"}, {"kind": "var", "name": "acc"}],
          "rhs": {
            "kind": "plain",
            "expr": {
              "kind": "ternary",
              "cond": {
                "kind": "bin",
                "op": "==",
                "left": {"kind": "var", "mod": null, "name": "n"},
                "right": {"kind": "num", "val": "0"}
              },
              "then": {"kind": "var", "mod": null, "name": "acc"},
              "else": {
                "kind": "app",
                "fn": {"kind": "var", "mod": null, "name": "sum_down"},
                "args": [
                  {
                    "kind": "bin",
                    "op": "-",
                    "left": {"kind": "var", "mod": null, "name": "n"},
                    "right": {"kind": "num", "val": "1"}
                  },
                  {
                    "kind": "bin",
                    "op": "+",
                    "left": {"kind": "var", "mod": null, "name": "acc"},
                    "right": {"kind": "var", "mod": null, "name": "n"}
                  }
                ]
              }
            }
          },
          "wheres": []
        }
      ]
    }"#;
    let out = compile_ast_json(json, &CompileOptions::default()).expect("self tail rec compiles");
    assert!(
        out.stats.loops_lowered >= 1,
        "self tail recursion must lower to a loop"
    );
}
