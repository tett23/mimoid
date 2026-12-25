use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::names::NameEnv;
use mimoid_ocaml::lower::{FRONTEND, collect_interface, compile_source, parse};
use std::path::Path;

/// Compile `(file name, source)` inputs as one program; the first is the entry.
fn compile_all(inputs: &[(&str, &str)]) -> Result<Vec<FrontendCoreModule>, String> {
    let inputs: Vec<(&Path, &str)> = inputs.iter().map(|(p, s)| (Path::new(*p), *s)).collect();
    compile_program(&FRONTEND, &inputs)
}

fn assert_program_prints(inputs: &[(&str, &str)], expected: &str) {
    let mods = compile_all(inputs).expect("compile program");
    assert_e2e_wasm_and_native(&mods, expected);
}

/// Compile one input on its own, as an entry or not.
fn compile_one(path: &str, src: &str, is_entry: bool) -> Result<FrontendCoreModule, String> {
    let path = Path::new(path);
    let cst = parse(src)?;
    let env = NameEnv::from_interfaces(&[collect_interface(path, &cst, 0)?]);
    compile_source(path, &cst, 0, is_entry, &env)
}

const LIB_ML: &str = r#"type tree = Leaf of int | Node of tree * tree
let rec sum_tree = function
  | Leaf x -> x
  | Node (l, r) -> sum_tree l + sum_tree r

let make_counter init =
  let r = ref init in
  fun d -> r := !r + d; !r

let mut_loop n =
  let a = Array.make n 0 in
  let b = Bytes.make n '\000' in
  let i = ref 0 in
  while !i < n do
    a.(!i) <- !i * 2;
    Bytes.set b !i (Char.chr ((!i + 65) mod 127));
    i := !i + 1
  done;
  a.(n - 1) + Char.code (Bytes.get b 0)
"#;

const MAIN_ML: &str = r#"exception Boom of int
let rec eff_test n =
  let open Effect in
  let open Effect.Deep in
  let module M = struct type _ Effect.t += Ask : int Effect.t end in
  try_with (fun () ->
    try
      if n < 0 then raise (Boom 99)
      else perform M.Ask + Lib_ml.sum_tree (Node (Leaf 10, Leaf n))
    with Boom k -> k + 100
  ) () {
    effc = fun (type a) (eff : a Effect.t) ->
      match eff with
      | M.Ask -> Some (fun (k : (a, _) continuation) -> continue k 42)
      | _ -> None
  }

let () =
  let c = Lib_ml.make_counter 10 in
  let r1 = c 5 in
  let r2 = c 7 in
  print_int r1; print_string " ";
  print_int r2; print_string " ";
  print_int (Lib_ml.mut_loop 10); print_string " ";
  print_int (eff_test 5); print_string " ";
  print_int (eff_test (-2)); print_newline ()
"#;

const RBSET_ML: &str = r#"type color = Red | Black
type tree = Empty | Node of color * tree * int * int * tree

let balance c l k v r =
  match c, l, k, v, r with
  | Black, Node (Red, Node (Red, a, xk, xv, b), yk, yv, c2), zk, zv, d
  | Black, Node (Red, a, xk, xv, Node (Red, b, yk, yv, c2)), zk, zv, d
  | Black, a, xk, xv, Node (Red, Node (Red, b, yk, yv, c2), zk, zv, d)
  | Black, a, xk, xv, Node (Red, b, yk, yv, Node (Red, c2, zk, zv, d)) ->
      Node (Red, Node (Black, a, xk, xv, b), yk, yv, Node (Black, c2, zk, zv, d))
  | _ -> Node (c, l, k, v, r)

let insert k v t =
  let rec ins = function
    | Empty -> Node (Red, Empty, k, v, Empty)
    | Node (c, l, x, y, r) ->
        if k < x then balance c (ins l) x y r
        else if k > x then balance c l x y (ins r)
        else Node (c, l, k, v, r)
  in
  match ins t with
  | Empty -> Empty
  | Node (_, l, x, y, r) -> Node (Black, l, x, y, r)

let rec find_opt k = function
  | Empty -> -1
  | Node (_, l, x, y, r) ->
      if k < x then find_opt k l
      else if k > x then find_opt k r
      else y

let rec fold_sum acc f = function
  | Empty -> acc
  | Node (_, l, k, v, r) ->
      let acc1 = fold_sum acc f l in
      let acc2 = f acc1 k v in
      fold_sum acc2 f r
"#;

const PARSER_ML: &str = r#"type state = { buf : bytes; len : int; pos : int }
type 'a p_res = Ok of 'a * state | Err of int

let make_state b n = { buf = b; len = n; pos = 0 }

let peek s =
  if s.pos < s.len then Char.code (Bytes.get s.buf s.pos) else -1

let bind p f s =
  match p s with
  | Err e -> Err e
  | Ok (a, s2) -> f a s2

let map p f s =
  match p s with
  | Err e -> Err e
  | Ok (a, s2) -> Ok (f a, s2)

let or_else p1 p2 s =
  match p1 s with
  | Ok _ as r -> r
  | Err _ -> p2 s

let satisfy pred s =
  let c = peek s in
  if c >= 0 && pred c then Ok (c, { buf = s.buf; len = s.len; pos = s.pos + 1 })
  else Err s.pos

let rec skip_spaces s =
  if peek s = 32 then skip_spaces { buf = s.buf; len = s.len; pos = s.pos + 1 }
  else Ok (0, s)

let token_char ch s =
  bind skip_spaces (fun _ s1 -> satisfy (fun c -> c = ch) s1) s

let parse_nat s =
  bind skip_spaces (fun _ s0 ->
    let rec digits acc count cur =
      let c = peek cur in
      if c >= 48 && c <= 57 then
        digits (acc * 10 + (c - 48)) (count + 1) { buf = cur.buf; len = cur.len; pos = cur.pos + 1 }
      else if count > 0 then Ok (acc, cur)
      else Err cur.pos
    in
    digits 0 0 s0) s

let rec parse_expr s =
  let rec tail lhs cur =
    match token_char 43 cur with
    | Ok (_, cur1) ->
        bind parse_term (fun rhs cur2 -> tail (lhs + rhs) cur2) cur1
    | Err _ ->
        match token_char 45 cur with
        | Ok (_, cur1) ->
            bind parse_term (fun rhs cur2 -> tail (lhs - rhs) cur2) cur1
        | Err _ -> Ok (lhs, cur)
  in
  bind parse_term tail s

and parse_term s =
  let rec tail lhs cur =
    match token_char 42 cur with
    | Ok (_, cur1) ->
        bind parse_factor (fun rhs cur2 -> tail (lhs * rhs) cur2) cur1
    | Err _ -> Ok (lhs, cur)
  in
  bind parse_factor tail s

and parse_factor s =
  or_else parse_nat (fun cur ->
    bind (token_char 40) (fun _ c1 ->
      bind parse_expr (fun v c2 ->
        map (token_char 41) (fun _ -> v) c2) c1) cur) s
"#;

const SUITE_ML: &str = r#"let rec check_queen col row dist qs =
  match qs with
  | [] -> true
  | q :: rest ->
      if q = col || q = col - dist || q = col + dist then false
      else check_queen col row (dist + 1) rest

let nqueens n =
  let rec place row col qs acc =
    if row = n then acc + 1
    else if col = n then acc
    else
      let acc1 =
        if check_queen col row 1 qs then place (row + 1) 0 (col :: qs) acc
        else acc
      in
      place row (col + 1) qs acc1
  in
  place 0 0 [] 0

let sqrt_newton x =
  let rec iter g steps =
    if steps = 0 then g
    else iter ((g +. x /. g) *. 0.5) (steps - 1)
  in
  iter (x *. 0.5) 20

let state_effect_prog init =
  let open Effect in
  let open Effect.Deep in
  let module S = struct
    type _ Effect.t += Get : int Effect.t | Put : int -> unit Effect.t
  end in
  let st = ref init in
  let comp () =
    let s0 = perform S.Get in
    perform (S.Put (s0 + 10));
    let s1 = perform S.Get in
    perform (S.Put (s1 * 2));
    perform S.Get + 7
  in
  match_with comp () {
    retc = (fun x -> x * 2);
    exnc = (fun e -> raise e);
    effc = fun (type a) (eff : a Effect.t) ->
      match eff with
      | S.Get -> Some (fun (k : (a, int) continuation) -> let cur : int = !st in continue k cur)
      | S.Put v -> Some (fun (k : (a, int) continuation) -> st := v; continue k ())
      | _ -> None
  }

let eff_acc n =
  let open Effect in
  let open Effect.Deep in
  let module E = struct type _ Effect.t += Emit : int -> int Effect.t end in
  let acc = ref 0 in
  let rec work i =
    if i = 0 then !acc
    else
      let v = perform (E.Emit i) in
      acc := !acc + v;
      work (i - 1)
  in
  try_with work n {
    effc = fun (type a) (eff : a Effect.t) ->
      match eff with
      | E.Emit k_in -> Some (fun (k : (a, _) continuation) -> continue k (k_in * k_in))
      | _ -> None
  }

let build_expr_bytes () =
  let codes = [| 40; 49; 50; 32; 43; 32; 51; 41; 32; 42; 32; 52; 32; 45; 32; 53 |] in
  let n = 16 in
  let b = Bytes.make n '\000' in
  let i = ref 0 in
  while !i < n do
    Bytes.set b !i (Char.chr codes.(!i));
    i := !i + 1
  done;
  (b, n)

let () =
  let t = ref Rbset_ml.Empty in
  let i = ref 1 in
  while !i <= 30 do
    t := Rbset_ml.insert ((!i * 7) mod 30) (!i * 3) !t;
    i := !i + 1
  done;
  let tree_sum = Rbset_ml.fold_sum 0 (fun acc k v -> acc + k + v) !t in
  let found = Rbset_ml.find_opt 14 !t in
  let missing = Rbset_ml.find_opt 999 !t in

  let b, n = build_expr_bytes () in
  let parse_val =
    match Parser_ml.parse_expr (Parser_ml.make_state b n) with
    | Parser_ml.Ok (v, _) -> v
    | Parser_ml.Err pos -> -pos
  in

  let q8 = nqueens 8 in
  let sq = int_of_float (sqrt_newton 2.0 *. 1000000.0) in
  let ef = eff_acc 10 in
  let st_eff = state_effect_prog 10 in

  print_int tree_sum; print_string " ";
  print_int found; print_string " ";
  print_int missing; print_string " ";
  print_int parse_val; print_string " ";
  print_int q8; print_string " ";
  print_int sq; print_string " ";
  print_int ef; print_string " ";
  print_int st_eff; print_newline ()
"#;

#[test]
fn ocaml_rejects_invalid_syntax() {
    let err =
        compile_all(&[("bad.ml", "let x = + +")]).expect_err("must reject invalid OCaml syntax");
    assert!(err.contains("syntax error"), "unexpected err: {err}");
}

#[test]
fn ocaml_multi1_e2e() {
    assert_program_prints(
        &[("main_ml.ml", MAIN_ML), ("lib_ml.ml", LIB_ML)],
        "15 22 83 57 199\n",
    );
}

#[test]
fn ocaml_suite_e2e() {
    assert_program_prints(
        &[
            ("suite_ml.ml", SUITE_ML),
            ("rbset_ml.ml", RBSET_ML),
            ("parser_ml.ml", PARSER_ML),
        ],
        "1830 6 -1 55 92 1414213 385 94\n",
    );
}

#[test]
fn adr0024_i4_ocaml_printf_mutual_rec_std_e2e() {
    let helper = r#"let add1 x = x + 1
let rec sum_to n = if n <= 0 then 0 else n + sum_to (n - 1)
"#;
    let driver = r#"let rec even n = if n = 0 then true else odd (n - 1)
and odd n = if n = 0 then false else even (n - 1)
let () =
  Printf.printf "%d %d %d\n" (Helper_ml.add1 41) (Helper_ml.sum_to 10) (if even 10 then 1 else 0);
  print_endline (string_of_int 99)
"#;
    assert_program_prints(
        &[("drv_ml.ml", driver), ("helper_ml.ml", helper)],
        "42 55 1\n99\n",
    );
}

// ADR 0051: unsupported declarations are reported, not silently dropped.

fn adr0051_compile(
    src: &str,
    is_entry: bool,
) -> Result<mimoid::frontend_ir::FrontendCoreModule, String> {
    compile_one("adr0051.ml", src, is_entry)
}

fn adr0051_assert_unsupported_in(src: &str, is_entry: bool, line: usize, col: usize, kind: &str) {
    let err = adr0051_compile(src, is_entry).expect_err("must report an unsupported declaration");
    let want = format!("{line}:{col}: unsupported declaration `{kind}`");
    assert!(err.contains(&want), "want `{want}`, got: {err}");
}

fn adr0051_assert_unsupported(src: &str, line: usize, col: usize, kind: &str) {
    adr0051_assert_unsupported_in(src, true, line, col, kind);
}

fn adr0051_fn_names(src: &str, is_entry: bool) -> Vec<String> {
    let m = adr0051_compile(src, is_entry).expect("compile");
    adr0051_names_of(&m)
}

/// The functions of `m` but those that `compile_library` takes out: the one with the exceptions
/// of the file (ADR 0279) and the one with the constructors of its types (ADR 0286).
fn adr0051_names_of(m: &FrontendCoreModule) -> Vec<String> {
    let names = m.funcs.iter().map(|f| f.name.clone());
    names
        .filter(|n| !n.ends_with("_ending_facts") && !n.ends_with(" ctor_order"))
        .collect()
}

fn adr0051_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("mimoid_adr0051_ocaml_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

const ADR0051_A2_SRC: &str = "module M = (val x)\n\nlet () = print_int 1\n";

#[test]
fn adr0051_i1_module_binding_is_reported() {
    adr0051_assert_unsupported(ADR0051_A2_SRC, 1, 1, "ModuleBinding");
}

#[test]
fn adr0051_i1_module_rec_is_reported() {
    adr0051_assert_unsupported(
        "module rec M : sig val f : int -> int end = struct let f x = x end\n",
        1,
        1,
        "RecModuleBindings",
    );
}

#[test]
fn adr0051_i1_class_is_reported() {
    adr0051_assert_unsupported(
        "class point = object method x = 1 end\n",
        1,
        1,
        "ClassDecls",
    );
}

#[test]
fn adr0051_i1_include_is_reported() {
    adr0051_assert_unsupported("include (val x)\n", 1, 1, "IncludeStmt");
}

#[test]
fn adr0051_i1_let_ext_is_reported() {
    let err = adr0051_compile("let%ext f x = x\n", true).expect_err("must report `let%ext`");
    // The text is the one of ADR 0277.
    assert_eq!(err, "1:1: unsupported extension `let%ext f x = x`");
}

#[test]
fn adr0051_i1_item_extension_is_reported() {
    adr0051_assert_unsupported("[%%ext let x = 1]\n", 1, 1, "ItemExtension");
}

#[test]
fn adr0051_i1_external_is_lowered_as_stub_per_adr0107() {
    // ADR 0107: unimplemented `external` lowers to a lazy-error stub rather than failing at
    // compile time when unused.
    let names = adr0051_fn_names(
        "external foo : int -> int = \"foo\"\nlet bar x = x\n",
        false,
    );
    assert!(names.iter().any(|n| n.ends_with("foo")));
    assert!(names.iter().any(|n| n.ends_with("bar")));
}

// ADR 0285 lowers these forms: they run in the order written.

#[test]
fn adr0051_i1_structure_head_expr_is_lowered_per_adr0285() {
    assert_program_prints(&[("main.ml", "print_int 1;;\nlet f x = x\n")], "1");
}

#[test]
fn adr0051_i1_expr_after_semisemi_is_lowered_per_adr0285() {
    assert_program_prints(&[("main.ml", "let f x = x\n;; print_int (f 1)\n")], "1");
}

#[test]
fn adr0051_i1_unit_let_outside_entry_is_lowered_per_adr0285() {
    assert_program_prints(&[("main.ml", ""), ("a.ml", "let () = print_int 1\n")], "1");
}

#[test]
fn adr0051_i1_pattern_let_is_lowered_per_adr0285() {
    assert_program_prints(
        &[("main.ml", "let (a, b) = (1, 2)\n;; print_int (a + b)\n")],
        "3",
    );
}

#[test]
fn adr0051_i1_unsupported_after_lowered_is_reported() {
    adr0051_assert_unsupported("let f x = x\n\ninclude (val x)\n", 3, 1, "IncludeStmt");
}

#[test]
fn adr0051_i2_empty_source_is_unchanged() {
    assert_eq!(adr0051_fn_names("", true), Vec::<String>::new());
    assert_eq!(adr0051_fn_names("", false), Vec::<String>::new());
}

#[test]
fn adr0051_i2_no_code_only_source_is_unchanged() {
    let src = "open List\n\ntype t = int\n\ntype shape = Circle of int | Square of int\n\nexception Boom of int\n\nmodule type S = sig val f : int -> int end\n\n[@@@warning \"-32\"]\n\nval f : int -> int\n";
    assert_eq!(adr0051_fn_names(src, false), Vec::<String>::new());
}

#[test]
fn adr0051_i2_existing_e2e_sources_are_unchanged() {
    // Recorded before ADR 0051 was implemented. ADR 0052 qualifies the names the lowering
    // generates with the module path and the input index (`Adr0051__1f0_`); the functions and
    // their order are unchanged. The entry sources are compiled with the files they use.
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], bool, &'a [&'a str]);
    let cases: [Case; 5] = [
        (
            LIB_ML,
            &[],
            false,
            &[
                "Adr0051__sum_tree",
                "Adr0051__1f0__lam_13",
                "Adr0051__make_counter",
                "Adr0051__mut_loop",
            ],
        ),
        (
            MAIN_ML,
            &[("lib_ml.ml", LIB_ML)],
            true,
            &[
                "Adr0051__1f0__lam_9",
                "Adr0051__1f0__lam_14",
                "Adr0051__1f0__lam_15",
                "Adr0051__eff_test",
                "Adr0051__1f0_main_entry",
                "mimoid_entry",
            ],
        ),
        (
            RBSET_ML,
            &[],
            false,
            &[
                "Adr0051__balance",
                "Adr0051__1f0_ins_143",
                "Adr0051__insert",
                "Adr0051__find_opt",
                "Adr0051__fold_sum",
            ],
        ),
        (
            PARSER_ML,
            &[],
            false,
            &[
                "Adr0051__make_state",
                "Adr0051__peek",
                "Adr0051__bind",
                "Adr0051__map",
                "Adr0051__or_else",
                "Adr0051__satisfy",
                "Adr0051__skip_spaces",
                "Adr0051__1f0__eta_Adr0051__skip_spaces_90",
                "Adr0051__1f0__lam_97",
                "Adr0051__1f0__lam_98",
                "Adr0051__token_char",
                "Adr0051__1f0_digits_102",
                "Adr0051__1f0__lam_123",
                "Adr0051__parse_nat",
                "Adr0051__1f0__eta_Adr0051__parse_term_140",
                "Adr0051__1f0__lam_144",
                "Adr0051__1f0__eta_Adr0051__parse_term_149",
                "Adr0051__1f0__lam_153",
                "Adr0051__1f0_tail_125",
                "Adr0051__1f0__eta_Adr0051__parse_term_154",
                "Adr0051__1f0__eta_Adr0051__1f0_tail_125_156",
                "Adr0051__parse_expr",
                "Adr0051__1f0__eta_Adr0051__parse_factor_171",
                "Adr0051__1f0__lam_175",
                "Adr0051__1f0_tail_160",
                "Adr0051__1f0__eta_Adr0051__parse_factor_176",
                "Adr0051__1f0__eta_Adr0051__1f0_tail_160_178",
                "Adr0051__parse_term",
                "Adr0051__1f0__eta_Adr0051__parse_nat_182",
                "Adr0051__1f0__pap_Adr0051__token_char_185",
                "Adr0051__1f0__eta_Adr0051__parse_expr_190",
                "Adr0051__1f0__pap_Adr0051__token_char_194",
                "Adr0051__1f0__lam_198",
                "Adr0051__1f0__lam_199",
                "Adr0051__1f0__lam_200",
                "Adr0051__1f0__lam_201",
                "Adr0051__parse_factor",
            ],
        ),
        (
            SUITE_ML,
            &[("rbset_ml.ml", RBSET_ML), ("parser_ml.ml", PARSER_ML)],
            true,
            &[
                "Adr0051__check_queen",
                "Adr0051__1f0_place_14",
                "Adr0051__nqueens",
                "Adr0051__1f0_iter_30",
                "Adr0051__sqrt_newton",
                "Adr0051__1f0_comp_36",
                "Adr0051__1f0__eta_Adr0051__1f0_comp_36_42",
                "Adr0051__1f0__lam_45",
                "Adr0051__1f0__lam_47",
                "Adr0051__1f0__lam_56",
                "Adr0051__1f0__lam_59",
                "Adr0051__1f0__lam_60",
                "Adr0051__state_effect_prog",
                "Adr0051__1f0_work_68",
                "Adr0051__1f0__eta_Adr0051__1f0_work_68_74",
                "Adr0051__1f0__lam_82",
                "Adr0051__1f0__lam_83",
                "Adr0051__eff_acc",
                "Adr0051__build_expr_bytes",
                "Adr0051__1f0__lam_120",
                "Adr0051__1f0_main_entry",
                "mimoid_entry",
            ],
        ),
    ];
    for (src, deps, is_entry, want) in cases {
        let names = if deps.is_empty() {
            adr0051_fn_names(src, is_entry)
        } else {
            let mut inputs = vec![("adr0051.ml", src)];
            inputs.extend_from_slice(deps);
            let mods = compile_all(&inputs).expect("compile");
            adr0051_names_of(&mods[0])
        };
        assert_eq!(names, want);
    }
}

#[test]
fn adr0051_i3_first_of_two_unsupported_is_reported() {
    adr0051_assert_unsupported(
        "include (val x)\n\nclass point = object method x = 1 end\n",
        1,
        1,
        "IncludeStmt",
    );
    adr0051_assert_unsupported(
        "class point = object method x = 1 end\n\ninclude (val x)\n",
        1,
        1,
        "ClassDecls",
    );
}

#[test]
fn adr0051_i4_dump_cst_exits_zero_on_unsupported() {
    let dir = adr0051_tmp_dir("i4");
    let src = dir.join("a.ml");
    std::fs::write(&src, ADR0051_A2_SRC).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-ocaml"))
        .arg(&src)
        .arg("--dump-cst")
        .output()
        .expect("run mimoid-ocaml");
    assert_eq!(
        out.status.code(),
        Some(0),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("=== CST") && stdout.contains("ModuleBinding"),
        "stdout: {stdout}"
    );
}

#[test]
fn adr0051_i5_cli_exits_one_without_output() {
    let dir = adr0051_tmp_dir("i5");
    let src = dir.join("a.ml");
    let obj = dir.join("a.o");
    std::fs::write(&src, ADR0051_A2_SRC).expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-ocaml"))
        .arg(&src)
        .arg("-o")
        .arg(&obj)
        .args(["--emit", "obj"])
        .output()
        .expect("run mimoid-ocaml");
    assert_eq!(out.status.code(), Some(1));
    assert!(!obj.exists(), "output file must not be created");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let want = format!(
        "ocaml: {}:1:1: unsupported declaration `ModuleBinding`",
        src.display()
    );
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}

// ADR 0052: module-qualified symbols and `open` resolution.

const ADR0052_UTIL: &str = "let f x = x + 1\n";

fn adr0052_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("mimoid_adr0052_ocaml_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

fn adr0052_assert_error(inputs: &[(&str, &str)], want: &str) {
    let err = compile_all(inputs).expect_err("must be rejected");
    assert!(err.contains(want), "want `{want}`, got: {err}");
}

#[test]
fn adr0052_i1_same_named_functions_and_lambdas_in_two_modules_link() {
    assert_program_prints(
        &[
            (
                "main.ml",
                "let () = print_int (A.f 1); print_string \" \"; print_int (B.f 10); print_newline ()\n",
            ),
            ("a.ml", "let f x = (fun y -> y + 1) x\n"),
            ("b.ml", "let f x = (fun y -> y * 2) x\n"),
        ],
        "2 20\n",
    );
}

#[test]
fn adr0052_i1_generated_names_are_qualified_by_module_and_input_index() {
    let mods = compile_all(&[
        ("main.ml", "let () = print_int (A.f 1)\n"),
        ("a.ml", "let f x = (fun y -> y + 1) x\n"),
    ])
    .expect("compile");
    let names: Vec<&str> = mods
        .iter()
        .flat_map(|m| m.funcs.iter())
        .map(|f| f.name.as_str())
        .collect();
    assert!(names.contains(&"A__f"), "{names:?}");
    assert!(names.contains(&"Main__1f0_main_entry"), "{names:?}");
    assert!(
        names.iter().any(|n| n.starts_with("A__1f1__lam_")),
        "{names:?}"
    );
}

const ADR0052_CTOR_A: &str =
    "type t = T of int\nlet get v = match v with T x -> x\nlet make x = T x\n";
const ADR0052_CTOR_B: &str = "type u = T of int * int\nlet get v = match v with T (x, y) -> x + y\nlet make x y = T (x, y)\n";

#[test]
fn adr0052_i2_same_named_constructors_with_different_arity_are_distinguished() {
    assert_program_prints(
        &[
            (
                "main.ml",
                "let () =\n  print_int (A.get (A.make 1) + B.get (B.make 2 3));\n  print_string \" \";\n  print_int (match A.T 5 with A.T x -> x);\n  print_string \" \";\n  print_int (match B.T (1, 2) with B.T (x, y) -> x * 10 + y);\n  print_newline ()\n",
            ),
            ("a.ml", ADR0052_CTOR_A),
            ("b.ml", ADR0052_CTOR_B),
        ],
        "6 5 12\n",
    );
}

#[test]
fn adr0052_i2_constructor_tags_differ_by_arity_and_builtins_are_fixed() {
    let mods = compile_all(&[
        ("main.ml", "let () = print_int (A.get (A.make 1))\n"),
        ("a.ml", ADR0052_CTOR_A),
        ("b.ml", ADR0052_CTOR_B),
    ])
    .expect("compile");
    let ctor = |m: &FrontendCoreModule, name: &str| {
        m.ctors
            .iter()
            .find(|c| c.name == name)
            .map(|c| (c.tag, c.arity))
    };
    // The symbol is the name and the number of arguments since ADR 0311.
    let of_name = |m: &FrontendCoreModule, arity| {
        let found = m
            .ctors
            .iter()
            .find(|c| c.name.starts_with("T") && c.arity == arity);
        found.map(|c| (c.tag, c.arity))
    };
    let a = of_name(&mods[1], 1).expect("T with one argument");
    let b = of_name(&mods[2], 2).expect("T with two arguments");
    assert_eq!(a.1, 1);
    assert_eq!(b.1, 2);
    assert_ne!(a.0, b.0);
    for m in &mods {
        assert!(ctor(m, "T").is_none());
        assert_eq!(ctor(m, "None"), Some((102, 0)));
        assert_eq!(ctor(m, "Some"), Some((103, 1)));
        assert_eq!(ctor(m, "_Cons"), Some((101, 2)));
    }
}

#[test]
fn adr0052_i3_unresolved_function_reports_line_and_column() {
    adr0052_assert_error(
        &[("main.ml", "let () =\n  print_int (g 1)\n")],
        "main.ml:2:14: unresolved name `g`",
    );
}

#[test]
fn adr0052_i3_reference_to_another_file_alone_is_unresolved() {
    adr0052_assert_error(
        &[("main.ml", "open Util\nlet () = print_int (f 41)\n")],
        "main.ml:1:1: unknown module `Util`",
    );
    adr0052_assert_error(
        &[("main.ml", "let () = print_int (Util.f 41)\n")],
        "main.ml:1:21: unresolved name `Util.f`",
    );
}

#[test]
fn adr0052_i3_unresolved_qualified_name_and_value_are_reported() {
    adr0052_assert_error(
        &[
            ("main.ml", "let () = print_int (Util.g 41)\n"),
            ("util.ml", ADR0052_UTIL),
        ],
        "main.ml:1:21: unresolved name `Util.g`",
    );
    adr0052_assert_error(
        &[("main.ml", "let () = print_int y\n")],
        "main.ml:1:20: unresolved name `y`",
    );
}

#[test]
fn adr0052_i3_unresolved_constructor_is_reported() {
    adr0052_assert_error(
        &[("main.ml", "let () = match Foo 1 with _ -> print_int 1\n")],
        "main.ml:1:16: unresolved name `Foo`",
    );
}

#[test]
fn adr0052_i3_unresolved_name_inside_match_arm_is_reported() {
    adr0052_assert_error(
        &[("main.ml", "let () = match 1 with _ -> print_int (g 1)\n")],
        "main.ml:1:39: unresolved name `g`",
    );
}

#[test]
fn adr0052_i3_cli_reports_unresolved_name_with_file() {
    let dir = adr0052_tmp_dir("i3_cli");
    let src = dir.join("main.ml");
    let exe = dir.join("m");
    std::fs::write(&src, "let () =\n  print_int (f 41)\n").expect("write source");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_mimoid-ocaml"))
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("run mimoid-ocaml");
    assert_eq!(out.status.code(), Some(1));
    assert!(!exe.exists(), "output file must not be created");
    let stderr = String::from_utf8_lossy(&out.stderr);
    let want = format!("ocaml: {}:2:14: unresolved name `f`", src.display());
    assert!(stderr.contains(&want), "want `{want}`, got: {stderr}");
}

#[test]
fn adr0052_i3_unknown_module_is_reported_and_stdlib_is_skipped() {
    adr0052_assert_error(
        &[("main.ml", "let () = print_int 1\nopen Nope\n")],
        "main.ml:2:1: unknown module `Nope`",
    );
    adr0052_assert_error(
        &[("main.ml", "let () = let open Nope in print_int 1\n")],
        "main.ml:1:14: unknown module `Nope`",
    );
    adr0052_assert_error(
        &[("main.ml", "module U = Nope\nlet () = print_int 1\n")],
        "main.ml:1:1: unknown module `Nope`",
    );
    assert_program_prints(
        &[(
            "main.ml",
            "open Stdlib\nopen List\nopen Printf\nlet () = let open Fun in print_int 1; print_newline ()\n",
        )],
        "1\n",
    );
}

fn adr0052_permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    (0..items.len())
        .flat_map(|i| {
            let mut rest = items.to_vec();
            let head = rest.remove(i);
            adr0052_permutations(&rest).into_iter().map(move |mut p| {
                p.insert(0, head.clone());
                p
            })
        })
        .collect()
}

#[test]
fn adr0052_i4_permuting_non_entry_inputs_keeps_the_output() {
    let main = (
        "main.ml",
        "open C\nlet () = print_int (h 5); print_newline ()\n",
    );
    let deps = [
        ("a.ml", "let f x = (fun y -> y + 1) x\n"),
        ("b.ml", "let g x = (fun y -> A.f y * 2) x\n"),
        ("c.ml", "open B\nlet h x = (fun y -> g y + A.f 0) x\n"),
    ];
    let perms = adr0052_permutations(&deps);
    assert_eq!(perms.len(), 6);
    for perm in perms {
        let mut inputs = vec![main];
        inputs.extend(perm);
        assert_program_prints(&inputs, "13\n");
    }
}

#[test]
fn adr0052_i5_a2_qualified_reference_prints_42() {
    assert_program_prints(
        &[
            (
                "main.ml",
                "let () = print_int (Util.f 41); print_newline ()\n",
            ),
            ("util.ml", ADR0052_UTIL),
        ],
        "42\n",
    );
}

#[test]
fn adr0052_i5_a2_open_reference_prints_42() {
    assert_program_prints(
        &[
            (
                "main.ml",
                "open Util\nlet () = print_int (f 41); print_newline ()\n",
            ),
            ("util.ml", ADR0052_UTIL),
        ],
        "42\n",
    );
}

#[test]
fn adr0052_i5_module_alias_and_local_open_resolve() {
    assert_program_prints(
        &[
            (
                "main.ml",
                "module U = Util\nlet () = print_int (U.f 41); print_string \" \"; print_int (let open Util in f 1); print_newline ()\n",
            ),
            ("util.ml", ADR0052_UTIL),
        ],
        "42 2\n",
    );
}

#[test]
fn adr0052_i5_open_brings_constructors_and_values() {
    assert_program_prints(
        &[
            (
                "main.ml",
                "open A\nlet k = f\nlet () = print_int (get (T 7) + (match make 1 with T x -> x) + k 1); print_newline ()\n",
            ),
            (
                "a.ml",
                "type t = T of int\nlet get v = match v with T x -> x\nlet make x = T x\nlet f x = x + 100\n",
            ),
        ],
        "109\n",
    );
}

#[test]
fn adr0052_i5_local_definition_shadows_open() {
    assert_program_prints(
        &[
            (
                "main.ml",
                "open Util\nlet () = let f x = x * 100 in print_int (f 2); print_newline ()\n",
            ),
            ("util.ml", ADR0052_UTIL),
        ],
        "200\n",
    );
}

#[test]
fn adr0052_i5_same_module_definition_shadows_open() {
    assert_program_prints(
        &[
            (
                "main.ml",
                "open Util\nlet f x = x * 10\nlet () = print_int (f 2); print_newline ()\n",
            ),
            ("util.ml", ADR0052_UTIL),
        ],
        "20\n",
    );
}

#[test]
fn adr0052_i6_later_open_shadows_earlier_open() {
    let a = ("a.ml", "let f x = x + 1\n");
    let b = ("b.ml", "let f x = x + 2\n");
    assert_program_prints(
        &[
            (
                "main.ml",
                "open A\nopen B\nlet () = print_int (f 40); print_newline ()\n",
            ),
            a,
            b,
        ],
        "42\n",
    );
    assert_program_prints(
        &[
            (
                "main.ml",
                "open B\nopen A\nlet () = print_int (f 40); print_newline ()\n",
            ),
            a,
            b,
        ],
        "41\n",
    );
}

// ADR 0054: unqualified constructors of other modules resolve when the name is unique.

const ADR0054_LEAF_A: &str = "type t = Leaf of int\nlet get = function Leaf x -> x\n";
const ADR0054_LEAF_B: &str = "type u = Leaf of int\nlet get = function Leaf x -> x * 100\n";

#[test]
fn adr0054_i1_unique_constructor_resolves_without_qualification() {
    assert_program_prints(
        &[("main_ml.ml", MAIN_ML), ("lib_ml.ml", LIB_ML)],
        "15 22 83 57 199\n",
    );
    // Patterns use the same step.
    assert_program_prints(
        &[
            (
                "main.ml",
                "let () = print_int (match A.make 7 with Leaf x -> x); print_newline ()\n",
            ),
            ("a.ml", "type t = Leaf of int\nlet make x = Leaf x\n"),
        ],
        "7\n",
    );
}

#[test]
fn adr0054_i2_constructor_in_two_modules_is_one_value() {
    // It was an error before ADR 0311.
    let main =
        "let () = print_int (A.get (Leaf 1)); print_int (B.get (Leaf 1)); print_newline ()\n";
    assert_program_prints(
        &[
            ("main.ml", main),
            ("b.ml", ADR0054_LEAF_B),
            ("a.ml", ADR0054_LEAF_A),
        ],
        "1100\n",
    );
}

#[test]
fn adr0054_i3_opened_module_constructor_wins() {
    assert_program_prints(
        &[
            (
                "main.ml",
                "open A\nlet () = print_int (A.get (Leaf 5)); print_newline ()\n",
            ),
            ("a.ml", ADR0054_LEAF_A),
            ("b.ml", ADR0054_LEAF_B),
        ],
        "5\n",
    );
    assert_program_prints(
        &[
            (
                "main.ml",
                "open B\nlet () = print_int (B.get (Leaf 5)); print_newline ()\n",
            ),
            ("a.ml", ADR0054_LEAF_A),
            ("b.ml", ADR0054_LEAF_B),
        ],
        "500\n",
    );
}

#[test]
fn adr0054_i1_constructor_in_no_module_is_unresolved() {
    adr0052_assert_error(
        &[
            ("main.ml", "let () = print_int (A.f (Leaf 1))\n"),
            ("a.ml", "let f x = 1\n"),
        ],
        "main.ml:1:26: unresolved name `Leaf`",
    );
}

#[test]
fn adr0054_i4_unqualified_function_of_another_module_is_unresolved() {
    adr0052_assert_error(
        &[
            ("main.ml", "let () = print_int (sum_tree (Lib_ml.Leaf 1))\n"),
            ("lib_ml.ml", LIB_ML),
        ],
        "main.ml:1:21: unresolved name `sum_tree`",
    );
}

#[test]
fn adr0054_i5_order_of_non_entry_inputs_does_not_matter() {
    let main = (
        "main.ml",
        "let () = print_int (B.get (Leaf 3) + A.n); print_newline ()\n",
    );
    let a = ("a.ml", "let n = 1\n");
    let b = ("b.ml", ADR0054_LEAF_B);
    assert_program_prints(&[main, a, b], "301\n");
    assert_program_prints(&[main, b, a], "301\n");
    let both = (
        "main.ml",
        "let () = print_int (A.get (Leaf 1)); print_newline ()\n",
    );
    assert_program_prints(&[both, ("a.ml", ADR0054_LEAF_A), b], "1\n");
    assert_program_prints(&[both, b, ("a.ml", ADR0054_LEAF_A)], "1\n");
}

// ADR 0056: nested modules (`module M = struct .. end`) and `include`.

fn adr0056_fn_names(inputs: &[(&str, &str)]) -> Vec<String> {
    compile_all(inputs)
        .expect("compile program")
        .iter()
        .flat_map(|m| m.funcs.iter().map(|f| f.name.clone()))
        .collect()
}

#[test]
fn adr0056_i1_nested_module_definitions_are_qualified() {
    let main = "module A = struct\n  type t = K of int\n  let f x = x + 1\nend\n\nmodule S : sig val g : int -> int end = struct let g x = x * 2 end\n\nlet () =\n  print_int (A.f 41); print_string \" \";\n  print_int (match A.K 3 with A.K n -> n); print_string \" \";\n  print_int (S.g 21); print_newline ()\n";
    assert_program_prints(&[("main.ml", main)], "42 3 42\n");
    let names = adr0056_fn_names(&[("main.ml", main)]);
    assert!(names.iter().any(|n| n == "Main__A__f"), "{names:?}");
    assert!(names.iter().any(|n| n == "Main__S__g"), "{names:?}");
    assert!(!names.iter().any(|n| n == "Main__f"), "{names:?}");
    // Another file reaches the nested module through the full path.
    assert_program_prints(
        &[
            (
                "main.ml",
                "let () = print_int (Lib.A.f 41); print_newline ()\n",
            ),
            ("lib.ml", "module A = struct let f x = x + 1 end\n"),
        ],
        "42\n",
    );
}

#[test]
fn adr0056_i3_qualified_reference_finds_the_innermost_nested_module() {
    let main = "module B = struct let f x = x + 100 end\n\nmodule A = struct\n  module B = struct let f x = x end\n  let g x = B.f x\nend\n\nlet () = print_int (A.g 42); print_string \" \"; print_int (B.f 1); print_newline ()\n";
    assert_program_prints(
        &[("main.ml", main), ("b.ml", "let f x = x + 1000\n")],
        "42 101\n",
    );
}

#[test]
fn adr0056_i2_inner_definition_shadows_outer() {
    let main = "let f x = x + 100\nlet k x = x * 10\n\nmodule A = struct\n  let f x = x + 1\n  let g x = f x\n  let h x = k x\nend\n\nlet () = print_int (A.g 41); print_string \" \"; print_int (A.h 4); print_string \" \"; print_int (f 0); print_newline ()\n";
    assert_program_prints(&[("main.ml", main)], "42 40 100\n");
}

#[test]
fn adr0056_i4_open_inside_nested_module_ends_with_it() {
    let m = ("m.ml", "let f x = x + 1\n");
    assert_program_prints(
        &[
            (
                "main.ml",
                "module A = struct\n  open M\n  let g x = f x\nend\n\nlet () = print_int (A.g 41); print_newline ()\n",
            ),
            m,
        ],
        "42\n",
    );
    adr0052_assert_error(
        &[
            (
                "main.ml",
                "module A = struct\n  open M\n  let g x = f x\nend\nlet () = print_int (f 1)\n",
            ),
            m,
        ],
        "main.ml:5:21: unresolved name `f`",
    );
}

#[test]
fn adr0056_i5_include_reexports_names_with_their_symbols() {
    let main = (
        "main.ml",
        "let () =\n  print_int (Cur.f 41); print_string \" \";\n  print_int (Cur.g 1); print_string \" \";\n  print_int (Cur.h 21); print_string \" \";\n  print_int (Cur.k 7); print_string \" \";\n  print_int (match Cur.K 5 with M.K n -> n); print_newline ()\n",
    );
    let cur = (
        "cur.ml",
        "include M\nlet g x = f x + 1\ninclude struct let h x = x * 2 end\nmodule N = struct let k x = x end\ninclude N\ninclude List\n",
    );
    let m = ("m.ml", "type t = K of int\nlet f x = x + 1\n");
    assert_program_prints(&[main, cur, m], "42 3 42 7 5\n");
    let names = adr0056_fn_names(&[main, cur, m]);
    assert!(names.iter().any(|n| n == "M__f"), "{names:?}");
    assert!(names.iter().any(|n| n == "Cur__h"), "{names:?}");
    assert!(names.iter().any(|n| n == "Cur__N__k"), "{names:?}");
    assert!(
        !names.iter().any(|n| n == "Cur__f" || n == "Cur__k"),
        "{names:?}"
    );
    adr0052_assert_error(
        &[("main.ml", "include Nope\nlet () = print_int 1\n")],
        "main.ml:1:1: unknown module `Nope`",
    );
}

#[test]
fn adr0056_i1_functor_application_stays_unsupported() {
    // ADR 0083 superseded functor definitions and applications (`tests/adr0083.rs`),
    // while first-class module unpack `(val x)` and `module rec` remain unsupported.
    adr0052_assert_error(
        &[("main.ml", "module M = (val x)\nlet () = print_int 1\n")],
        "main.ml:1:1: unsupported declaration `ModuleBinding`",
    );
    adr0052_assert_error(
        &[("main.ml", "include (val x)\nlet () = print_int 1\n")],
        "main.ml:1:1: unsupported declaration `IncludeStmt`",
    );
    adr0052_assert_error(
        &[(
            "main.ml",
            "module rec M : sig val f : int -> int end = struct let f x = x end\nlet () = print_int 1\n",
        )],
        "main.ml:1:1: unsupported declaration `RecModuleBindings`",
    );
}

#[test]
fn adr0056_i7_permuting_non_entry_inputs_keeps_the_output() {
    let main = (
        "main.ml",
        "let () = print_int (C.D.h 5); print_string \" \"; print_int (C.f 1); print_newline ()\n",
    );
    let deps = [
        ("a.ml", "module In = struct let f x = x + 1 end\n"),
        (
            "b.ml",
            "include A.In\nmodule G = struct let g x = f x * 2 end\n",
        ),
        (
            "c.ml",
            "include B\nmodule D = struct let h x = B.G.g x + f 0 end\n",
        ),
    ];
    let perms = adr0052_permutations(&deps);
    for perm in perms {
        let mut inputs = vec![main];
        inputs.extend(perm);
        assert_program_prints(&inputs, "13 2\n");
    }
}

#[test]
fn adr0056_i5_include_resolves_local_module_alias_and_non_self_nested() {
    let string0 = (
        "string0.ml",
        "module String = struct\n  external raw_len : string -> int = \"%string_length\"\n  let length s = raw_len s + 10\nend\ninclude String\n",
    );
    let string_ml = ("string.ml", "module String = String0\ninclude String\n");
    let main = ("main.ml", "let () = print_int (String.length \"abc\")\n");
    assert_program_prints(&[main, string_ml, string0], "13");

    // `module Stdlib = struct include Stdlib ... end` resolves `Stdlib` to the outer module.
    let shadow_stdlib = (
        "main.ml",
        "module Stdlib = struct\n  include Stdlib\n  let extra x = x + 1\nend\nlet () = print_int (Stdlib.succ 40); print_string \" \"; print_int (Stdlib.extra 1)\n",
    );
    assert_program_prints(&[shadow_stdlib], "41 2");

    // Signature-constrained module alias `module M : S = Lib`.
    let sig_alias = (
        "main.ml",
        "module M : sig val f : int -> int end = Lib\nlet () = print_int (M.f 41)\n",
    );
    let lib = ("lib.ml", "let f x = x + 1\n");
    assert_program_prints(&[sig_alias, lib], "42");
}

#[test]
fn adr0053_a1_ref_2pow35() {
    assert_program_prints(
        &[(
            "main.ml",
            r#"let () =
  let sum = ref 0 in
  for n = 1 to 1000 do
    let r = ref (n * 8 + 34359738368) in
    sum := !sum + (!r - !r + 1)
  done;
  print_int !sum; print_newline ()
"#,
        )],
        "1000\n",
    );
}

#[test]
fn adr0053_a2_int64_list_and_map() {
    assert_program_prints(
        &[(
            "main.ml",
            r#"let rec assoc_find k = function
  | [] -> 0
  | (k0, v) :: rest -> if k = k0 then v else assoc_find k rest

let () =
  let a = Int.max_int in
  let b = Int.min_int in
  let c = (1 lsl 35) + 8 in
  let xs = [a; b; c] in
  let m = [(1, a); (2, b); (3, c)] in
  List.iter (fun v -> print_int v; print_char ' ') xs;
  print_int (assoc_find 1 m); print_char ' ';
  print_int (assoc_find 2 m); print_char ' ';
  print_int (assoc_find 3 m); print_newline ()
"#,
        )],
        "4611686018427387903 -4611686018427387904 34359738376 4611686018427387903 -4611686018427387904 34359738376\n",
    );
}

#[test]
fn adr0067_i2_phys_eq_lists() {
    assert_program_prints(
        &[(
            "main.ml",
            r#"let () =
  let a = [1; 2] in
  let b = [1; 2] in
  print_string (if a == a then "true" else "false");
  print_char ' ';
  print_string (if a == b then "true" else "false");
  print_newline ()
"#,
        )],
        "true false\n",
    );
}

#[test]
fn adr0067_i6_unknown_land_asr() {
    assert_program_prints(
        &[(
            "main.ml",
            r#"let f x = (x land 1, x asr 1)
let () =
  let (a, _) = f (1 lsl 62) in
  let (_, d) = f 2 in
  print_int a; print_char ' '; print_int d; print_newline ()
"#,
        )],
        "0 1\n",
    );
}

#[test]
fn adr0146_i4_unused_raw_field_is_not_dropped_on_reuse() {
    for (body, expected) in [
        ("(x land 1, x asr 1)", "0 1\n"),
        ("(x land 1, float_of_int x *. 2.0)", "0 4\n"),
    ] {
        let read = if body.contains("float") {
            "int_of_float d"
        } else {
            "d"
        };
        let src = format!(
            r#"let () = let f x = {body} in
  let (a, _) = f (1 lsl 61) in
  let (_, d) = f 2 in
  print_int a; print_char ' '; print_int ({read}); print_newline ()
"#
        );
        assert_program_prints(&[("main.ml", &src)], expected);
    }
}
