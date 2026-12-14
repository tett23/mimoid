use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_ocaml::lower::compile_source;
use std::path::Path;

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
    let err = compile_source(Path::new("bad.ml"), "let x = + +", true)
        .expect_err("must reject invalid OCaml syntax");
    assert!(err.contains("syntax error"), "unexpected err: {err}");
}

#[test]
fn ocaml_multi1_e2e() {
    let main_m = compile_source(Path::new("main_ml.ml"), MAIN_ML, true).expect("compile main_ml");
    let lib_m = compile_source(Path::new("lib_ml.ml"), LIB_ML, false).expect("compile lib_ml");
    assert_e2e_wasm_and_native(&[main_m, lib_m], "15 22 83 57 199\n");
}

#[test]
fn ocaml_suite_e2e() {
    let main_m =
        compile_source(Path::new("suite_ml.ml"), SUITE_ML, true).expect("compile suite_ml");
    let rb_m = compile_source(Path::new("rbset_ml.ml"), RBSET_ML, false).expect("compile rbset_ml");
    let pr_m =
        compile_source(Path::new("parser_ml.ml"), PARSER_ML, false).expect("compile parser_ml");
    assert_e2e_wasm_and_native(&[main_m, rb_m, pr_m], "1830 6 -1 55 92 1414213 385 94\n");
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
    let m_drv = compile_source(Path::new("drv_ml.ml"), driver, true).expect("compile driver");
    let m_hlp = compile_source(Path::new("helper_ml.ml"), helper, false).expect("compile helper");
    assert_e2e_wasm_and_native(&[m_drv, m_hlp], "42 55 1\n99\n");
}

// ADR 0051: unsupported declarations are reported, not silently dropped.

fn adr0051_compile(
    src: &str,
    is_entry: bool,
) -> Result<mimoid::frontend_ir::FrontendCoreModule, String> {
    compile_source(Path::new("adr0051.ml"), src, is_entry)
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
    m.funcs.iter().map(|f| f.name.clone()).collect()
}

fn adr0051_tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir =
        std::env::temp_dir().join(format!("mimoid_adr0051_ocaml_{}_{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

const ADR0051_A2_SRC: &str = "module M = struct let f x = x + 1 end\n\nlet () = print_int 1\n";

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
    adr0051_assert_unsupported("include List\n", 1, 1, "IncludeStmt");
}

#[test]
fn adr0051_i1_let_ext_is_reported() {
    adr0051_assert_unsupported("let%ext f x = x\n", 1, 1, "LetBindings");
}

#[test]
fn adr0051_i1_item_extension_is_reported() {
    adr0051_assert_unsupported("[%%ext let x = 1]\n", 1, 1, "ItemExtension");
}

#[test]
fn adr0051_i1_external_is_reported() {
    adr0051_assert_unsupported(
        "external foo : int -> int = \"foo\"\n",
        1,
        1,
        "PrimitiveDecl",
    );
}

#[test]
fn adr0051_i1_structure_head_expr_is_reported() {
    adr0051_assert_unsupported("print_int 1;;\nlet f x = x\n", 1, 1, "StrExp");
}

#[test]
fn adr0051_i1_expr_after_semisemi_is_reported() {
    adr0051_assert_unsupported("let f x = x\n;; print_int 1\n", 2, 4, "StrExp");
}

#[test]
fn adr0051_i1_unit_let_outside_entry_is_reported() {
    adr0051_assert_unsupported_in("let () = print_int 1\n", false, 1, 5, "LetBindingBody");
}

#[test]
fn adr0051_i1_pattern_let_is_reported() {
    adr0051_assert_unsupported("let (a, b) = (1, 2)\n", 1, 5, "LetBindingBody");
}

#[test]
fn adr0051_i1_unsupported_after_lowered_is_reported() {
    adr0051_assert_unsupported("let f x = x\n\ninclude List\n", 3, 1, "IncludeStmt");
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
    // Recorded before ADR 0051 was implemented.
    let cases: [(&str, bool, &[&str]); 5] = [
        (
            LIB_ML,
            false,
            &[
                "Adr0051__sum_tree",
                "_lam_13",
                "Adr0051__make_counter",
                "Adr0051__mut_loop",
            ],
        ),
        (
            MAIN_ML,
            true,
            &[
                "_lam_6",
                "_lam_11",
                "_lam_12",
                "Adr0051__eff_test",
                "Adr0051__main_entry",
                "mimoid_entry",
            ],
        ),
        (
            RBSET_ML,
            false,
            &[
                "Adr0051__balance",
                "Adr0051__ins_143",
                "Adr0051__insert",
                "Adr0051__find_opt",
                "Adr0051__fold_sum",
            ],
        ),
        (
            PARSER_ML,
            false,
            &[
                "Adr0051__make_state",
                "Adr0051__peek",
                "Adr0051__bind",
                "Adr0051__map",
                "Adr0051__or_else",
                "Adr0051__satisfy",
                "Adr0051__skip_spaces",
                "_eta_Adr0051__skip_spaces_75",
                "_lam_80",
                "_lam_81",
                "Adr0051__token_char",
                "Adr0051__digits_85",
                "_lam_102",
                "Adr0051__parse_nat",
                "_eta_Adr0051__parse_term_118",
                "_lam_122",
                "_eta_Adr0051__parse_term_126",
                "_lam_130",
                "Adr0051__tail_104",
                "_eta_Adr0051__parse_term_131",
                "_eta_Adr0051__tail_104_133",
                "Adr0051__parse_expr",
                "_eta_Adr0051__parse_factor_147",
                "_lam_151",
                "Adr0051__tail_137",
                "_eta_Adr0051__parse_factor_152",
                "_eta_Adr0051__tail_137_154",
                "Adr0051__parse_term",
                "_eta_Adr0051__parse_nat_158",
                "_pap_Adr0051__token_char_161",
                "_eta_Adr0051__parse_expr_166",
                "_pap_Adr0051__token_char_170",
                "_lam_174",
                "_lam_175",
                "_lam_176",
                "_lam_177",
                "Adr0051__parse_factor",
            ],
        ),
        (
            SUITE_ML,
            true,
            &[
                "Adr0051__check_queen",
                "Adr0051__place_12",
                "Adr0051__nqueens",
                "Adr0051__iter_20",
                "Adr0051__sqrt_newton",
                "Adr0051__comp_25",
                "_eta_Adr0051__comp_25_31",
                "_lam_34",
                "_lam_36",
                "_lam_45",
                "_lam_48",
                "_lam_49",
                "Adr0051__state_effect_prog",
                "Adr0051__work_56",
                "_eta_Adr0051__work_56_62",
                "_lam_70",
                "_lam_71",
                "Adr0051__eff_acc",
                "Adr0051__build_expr_bytes",
                "_lam_104",
                "Adr0051__main_entry",
                "mimoid_entry",
            ],
        ),
    ];
    for (src, is_entry, want) in cases {
        assert_eq!(adr0051_fn_names(src, is_entry), want);
    }
}

#[test]
fn adr0051_i3_first_of_two_unsupported_is_reported() {
    adr0051_assert_unsupported(
        "include List\n\nclass point = object method x = 1 end\n",
        1,
        1,
        "IncludeStmt",
    );
    adr0051_assert_unsupported(
        "class point = object method x = 1 end\n\ninclude List\n",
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
