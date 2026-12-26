//! ADR 0064: the OCaml standard library from the ocaml/ocaml sources, the `external` table,
//! the exceptions of `Stdlib`, local opens, `p as x :: z` and `~_:` / `?_:` labels.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps};
use mimoid_ocaml::lower::{FRONTEND, dump_cst};
use std::path::Path;

fn compile_all(inputs: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let inputs: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs)
}

/// Compile `inputs` and run the program natively and on Wasm.
fn assert_prints(inputs: &[(&str, &str)], expected: &str) {
    let mods = compile_all(inputs).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

fn assert_main_prints(main: &str, expected: &str) {
    assert_prints(&[("main.ml", main)], expected);
}

#[test]
fn adr0064_i1_list_map_and_string_concat_resolve_in_the_library() {
    assert_main_prints(
        "let () = print_string (String.concat \",\" (List.map string_of_int [1; 2; 3]))\n",
        "1,2,3",
    );
}

#[test]
fn adr0064_i1_printf_keeps_the_name_matched_lowering() {
    assert_main_prints("let () = Printf.printf \"%d-%s\\n\" 42 \"x\"\n", "42-x\n");
}

#[test]
fn adr0064_i2_string_length_external_gives_the_ocaml_result() {
    assert_main_prints("let () = print_int (String.length \"abc\")\n", "3");
}

/// Boundary values of the tabled operations against what OCaml prints for them.
#[test]
fn adr0064_i2_tabled_externals_match_ocaml_at_boundary_values() {
    let main = "let p i = print_string (string_of_int i); print_char ' '\n\
let () =\n\
  p (String.length \"\");\n\
  p (string_of_int (-12) |> String.length);\n\
  p (abs (-5));\n\
  p (succ 0); p (pred 0);\n\
  p (compare 1 2); p (compare 2 2); p (compare 3 2);\n\
  p (Char.code 'A'); p (Char.code (Char.chr 255));\n\
  p (List.length []); p (List.length [1; 2; 3]);\n\
  p (Bytes.length (Bytes.make 3 'z'));\n\
  p (Char.code (Bytes.get (Bytes.make 2 'q') 1));\n\
  p (Array.length (Array.make 0 1)); p ((Array.make 4 7).(3));\n\
  p (min 3 (-3)); p (max 3 (-3));\n\
  p (Option.value (Some 4) ~default:0); p (Option.value None ~default:9);\n\
  p (max_int + 1 - min_int);\n\
  print_string (String.concat \"\" []); print_string (String.concat \"-\" [\"a\"]);\n\
  print_newline ()\n";
    assert_main_prints(
        main,
        "0 3 5 1 -1 -1 0 1 65 255 0 3 3 113 0 7 -3 3 4 9 0 a\n",
    );
}

#[test]
fn adr0064_i3_untabled_external_in_an_unused_definition_does_not_stop_lowering() {
    assert_main_prints("let () = print_int (Obj.magic 42)\n", "42");
}

#[test]
fn adr0064_i3_call_of_an_untabled_external_traps_at_runtime() {
    let mods = compile_all(&[(
        "main.ml",
        "let () = print_int (Obj.reachable_words (Obj.repr 1))\n",
    )])
    .expect("ADR 0107: untabled external lowers to lazy-error stub");
    mimoid_lang_common::harness::assert_e2e_wasm_and_native_traps(
        &mods,
        "unsupported external `caml_obj_reachable_words`",
    );
}

#[test]
fn adr0064_i4_input_module_takes_precedence_over_the_library() {
    assert_prints(
        &[
            ("main.ml", "let () = print_int (List.length [1; 2])\n"),
            ("list.ml", "let length _ = 99\n"),
        ],
        "99",
    );
}

#[test]
fn adr0064_i5_percent_external_in_an_input_is_lowered_by_the_table() {
    assert_main_prints(
        "external id : 'a -> 'a = \"%identity\"\nlet () = print_int (id 42)\n",
        "42",
    );
}

#[test]
fn adr0064_i5_c_external_in_an_input_traps_at_runtime() {
    let mods = compile_all(&[(
        "main.ml",
        "external f : int -> int = \"my_c_stub\"\nlet () = print_int (f 1)\n",
    )])
    .expect("ADR 0107: unimplemented C external lowers to lazy-error stub");
    mimoid_lang_common::harness::assert_e2e_wasm_and_native_traps(
        &mods,
        "unsupported external `my_c_stub`",
    );
}

#[test]
fn adr0064_i6_stdlib_exceptions_are_raised_and_caught() {
    assert_main_prints(
        "let () = try raise Not_found with Not_found -> print_string \"nf\"\n",
        "nf",
    );
    assert_main_prints(
        "let () =\n  (try failwith \"boom\" with Failure m -> print_string m);\n  (try invalid_arg \"ia\" with Invalid_argument m -> print_string m);\n  (try raise Exit with Exit -> print_string \"exit\");\n  (try ignore (List.hd []) with Failure m -> print_string m);\n  (try raise Stdlib.Not_found with Not_found -> print_string \"!\")\n",
        "boomiaexithd!",
    );
}

#[test]
fn adr0064_i7_local_open_resolves_names_in_the_opened_module() {
    assert_main_prints("let () = print_int List.(length [1; 2])\n", "2");
    assert_main_prints(
        "let () = print_int (List.length List.[1; 2; 3]); print_int (Array.length Array.[| 1 |])\n",
        "31",
    );
    // The opened names hold only inside the parentheses.
    assert_prints(
        &[
            (
                "main.ml",
                "let length _ = 7\nlet () = print_int M.(length 1); print_int (length 1)\n",
            ),
            ("m.ml", "let length x = x + 40\n"),
        ],
        "417",
    );
}

#[test]
fn adr0064_i8_as_pattern_before_cons_binds_the_head() {
    assert_main_prints(
        "let () = match [1; 2] with x as y :: _ -> print_int (x + y) | [] -> ()\n",
        "2",
    );
}

#[test]
fn adr0064_i8_unnamed_label_arguments_parse() {
    let src = "let v = [%message \"x\" ~_:(1)]\nlet w = f ?_:(Some 2) ~_:x\n";
    dump_cst(src).expect("--dump-cst parses `~_:` and `?_:`");
}

#[test]
fn adr0064_i8_dump_cst_cli_exits_zero_on_unnamed_labels() {
    let dir = std::env::temp_dir().join(format!("mimoid_adr0064_ocaml_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let file = dir.join("int_repr.ml");
    std::fs::write(&file, "let v = [%message \"x\" ~_:(1)]\n").expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-ocaml"))
        .arg("--dump-cst")
        .arg(&file)
        .output()
        .expect("run mimoid-ocaml");
    assert!(
        out.status.success(),
        "--dump-cst must exit 0: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn adr0064_i2_tabled_bytes_bswap_field_immut_and_loc_pos_match_ocaml() {
    let main = "\
external bswap16 : int -> int = \"%bswap16\"
external bswap32 : int32 -> int32 = \"%bswap_int32\"
external bswap64 : int64 -> int64 = \"%bswap_int64\"
external bswap_nat : nativeint -> nativeint = \"%bswap_native\"
external f0 : int * int -> int = \"%field0_immut\"
external f1 : int * int -> int = \"%field1_immut\"
external b_set16 : bytes -> int -> int -> unit = \"%caml_bytes_set16\"
external b_get16 : bytes -> int -> int = \"%caml_bytes_get16\"
external b_get16u : bytes -> int -> int = \"%caml_bytes_get16u\"
external b_set32 : bytes -> int -> int32 -> unit = \"%caml_bytes_set32\"
external b_get32 : bytes -> int -> int32 = \"%caml_bytes_get32\"
external b_set64 : bytes -> int -> int64 -> unit = \"%caml_bytes_set64\"
external b_get64 : bytes -> int -> int64 = \"%caml_bytes_get64\"
external s_get16 : string -> int -> int = \"%caml_string_get16\"
external s_get32 : string -> int -> int32 = \"%caml_string_get32\"
external s_get64 : string -> int -> int64 = \"%caml_string_get64\"
let () =
  let b = Bytes.make 8 '\\000' in
  b_set16 b 0 4660;
  print_int (b_get16 b 0); print_char ' ';
  print_int (b_get16u b 0); print_char ' ';
  print_int (bswap16 4660); print_char ' ';
  b_set32 b 0 (Int32.of_int 16909060);
  print_int (Int32.to_int (b_get32 b 0)); print_char ' ';
  print_int (Int32.to_int (bswap32 (Int32.of_int 16909060))); print_char ' ';
  b_set64 b 0 (Int64.of_int 72623859790382856);
  print_int (Int64.to_int (b_get64 b 0)); print_char ' ';
  print_int (Int64.to_int (bswap64 (Int64.of_int 72623859790382856))); print_char ' ';
  print_int (Nativeint.to_int (bswap_nat (Nativeint.of_int 72623859790382856))); print_char ' ';
  let s = Bytes.to_string b in
  print_int (s_get16 s 0); print_char ' ';
  print_int (Int32.to_int (s_get32 s 0)); print_char ' ';
  print_int (Int64.to_int (s_get64 s 0)); print_char ' ';
  print_int (f0 (11, 22)); print_char ' ';
  print_int (f1 (11, 22)); print_char ' ';
  let (_, _, _, _) = __POS__ in
  let ((_, _, _, _), pv) = __POS_OF__ 7 in
  print_int pv; print_char ' ';
  (try ignore (b_get16 (Bytes.make 1 'a') 0) with Invalid_argument _ -> print_string \"oob16\");
  print_newline ()
";
    assert_main_prints(
        main,
        "4660 4660 13330 16909060 67305985 72623859790382856 578437695752307201 578437695752307201 1800 84281096 72623859790382856 11 22 7 oob16\n",
    );
}

/// The high and the low 32 bits of the floats that the library makes from their bits, as OCaml
/// 5.5.2 prints them.
#[test]
fn adr0064_i2_floats_made_from_bits_match_ocaml() {
    let main = "let p v =\n\
  let bits = Int64.bits_of_float v in\n\
  print_int (Int64.to_int (Int64.shift_right_logical bits 32)); print_char ',';\n\
  print_int (Int64.to_int (Int64.logand bits 0xFFFFFFFFL)); print_char ' '\n\
let () =\n\
  p infinity; p neg_infinity; p nan; p max_float; p min_float; p epsilon_float;\n\
  p Float.infinity; p Float.neg_infinity; p Float.nan; p Float.quiet_nan; p Float.signaling_nan;\n\
  p Float.max_float; p Float.min_float; p Float.epsilon;\n\
  p (-0.0); p 1.5; p (Int64.float_of_bits 1L)\n";
    assert_main_prints(
        main,
        "2146435072,0 4293918720,0 2146959360,1 2146435071,4294967295 1048576,0 1018167296,0 \
         2146435072,0 4293918720,0 2146959360,1 2146959360,1 2146435072,1 \
         2146435071,4294967295 1048576,0 1018167296,0 \
         2147483648,0 1073217536,0 0,1 ",
    );
}

/// The output of OCaml 5.5.2 for the same program.
#[test]
fn adr0064_i2_hashes_match_ocaml() {
    assert_main_prints(
        include_str!("adr0064_hash.ml"),
        include_str!("adr0064_hash.txt"),
    );
}

/// The output of OCaml 5.5.2, with the order of the tables, for the same program.
#[test]
fn adr0064_i2_hash_tables_match_ocaml() {
    assert_main_prints(
        include_str!("adr0064_hashtbl.ml"),
        include_str!("adr0064_hashtbl.txt"),
    );
}

/// What the types do not tell stops the program instead of giving another hash.
#[test]
fn adr0064_i2_a_hash_that_is_not_known_stops() {
    for (src, message) in [
        ("Hashtbl.hash (fun x -> x + 1)", "the hash of a function"),
        (
            "exception E of int let _ = Hashtbl.hash (E 1)",
            "the hash of the constructor `E_1`",
        ),
        (
            "type t1 = X | Y type t2 = Y | X let _ = Hashtbl.hash X",
            "the hash of the constructor `X_0` that several types declare",
        ),
        (
            "type f = float type r = { a : f; b : f } let _ = Hashtbl.hash { a = 1.; b = 2. }",
            "the hash of a record of floats whose type has no `float`",
        ),
    ] {
        let src = if src.contains("let _") {
            src.to_owned()
        } else {
            format!("let _ = {src}")
        };
        let mods = compile_all(&[("main.ml", &src)]).expect("compile");
        assert_e2e_wasm_and_native_traps(&mods, message);
    }
}
