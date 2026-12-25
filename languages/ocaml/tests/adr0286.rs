//! ADR 0286: comparison by structure, and the bounds of arrays.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{
    assert_e2e_stops_after, assert_e2e_without_and_with_optimization, assert_wasip1,
};
use mimoid_ocaml::lower::FRONTEND;
use std::cmp::Ordering;
use std::fmt::Write;

/// `b` prints a boolean, `dyn` copies a string at run time, and `t` prints `I` for the exception
/// of a functional value.
const PRELUDE: &str = r#"let b x = print_string (if x then "t" else "f")
let dyn s = String.concat "" [s; ""]
let t f = try f () with Invalid_argument "compare: functional value" -> print_string "I"
"#;

fn compile(source: &str) -> Vec<FrontendCoreModule> {
    compile_files(&[("main.ml", source)])
}

fn compile_files(files: &[(&str, &str)]) -> Vec<FrontendCoreModule> {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(p, s)| SourceText::utf8(*p, *s))
        .collect();
    compile_program(&FRONTEND, &sources).expect("compile OCaml")
}

fn assert_modules_print(mods: &[FrontendCoreModule], expected: &str) {
    assert_e2e_without_and_with_optimization(mods, expected);
    assert_wasip1(mods, expected);
}

/// The program `PRELUDE` and `source` prints `expected`, on both targets, with and without
/// optimization.
fn assert_prints(source: &str, expected: &str) {
    assert_modules_print(&compile(&format!("{PRELUDE}{source}")), expected);
}

fn has_comparison_functions(source: &str) -> bool {
    compile(source)
        .iter()
        .flat_map(|m| &m.funcs)
        .any(|f| f.name.starts_with("Mimoid_compare__"))
}

#[test]
fn adr0286_i1_equal_values_have_equal_contents() {
    assert_prints(
        r#"let f a b = a = b
type r = { x : int; mutable y : string }
let () =
  b (Some 1 = Some 1); b (Some 1 = Some 2); b (Some 1 = None); b (None = Some 1);
  b (dyn "ab" = "ab"); b (dyn "ab" = dyn "ab"); b (dyn "ab" <> "ab");
  b (dyn "" = dyn "a"); b (List.mem (dyn "a") ["b"; "a"]);
  b ([nan] = [nan]); b ([nan] <> [nan]); b (f 0.0 (-0.0)); b (f nan nan);
  b (Some max_int = Some min_int); b (Some max_int = Some max_int);
  b ({ x = 1; y = "a" } = { x = 1; y = dyn "a" });
  b ({ x = 1; y = "a" } = { x = 1; y = dyn "b" });
  b (ref 1 = ref 1); b (ref 1 = ref 2);
  b ([|1; 2|] = [|1; 2|]); b ([|1; 2|] = [|1; 3|]); b ([||] = [|1|]);
  b (Bytes.of_string "ab" = Bytes.of_string (dyn "ab"));
  b (Some 5L = Some 5L); b (Some 'a' = Some 'b'); b ((1, 2, 3, 4, 5) = (1, 2, 3, 4, 5));
  b (() = ()); b ((1, true) = (1, true));
  b (Not_found = Not_found); b (Failure "a" = Failure (dyn "a")); b (Failure "a" = Not_found)
"#,
        "tfffttfftfttffttftftffttftttttf",
    );
}

#[test]
fn adr0286_i1_functions_of_the_library_compare_contents() {
    assert_prints(
        r#"module S = Set.Make (struct type t = int * int let compare = compare end)
module F = Map.Make (Float)
external eq : 'a -> 'a -> bool = "caml_equal"
external lt : 'a -> 'a -> bool = "caml_lessthan"
external cmp : 'a -> 'a -> int = "caml_compare"
let () =
  print_int (List.assoc (1, 2) [((0, 0), 1); ((1, dyn "ab" |> String.length), 5)]);
  print_int (S.cardinal (S.of_list [(1, 2); (1, 2); (0, 3)]));
  F.iter (fun _ n -> print_int n) (F.add (-1.5) 1 (F.add (-2.5) 2 F.empty));
  List.iter print_string (List.sort compare ["b"; "a"; "ab"]);
  List.iter (fun (s, n) -> print_string s; print_int n)
    (List.sort compare [("b", 1); ("a", 2); ("a", 1)]);
  List.iter print_int (List.sort_uniq compare [3; 1; 2; 3]);
  b (List.for_all2 ( = ) [Some 1.5] [Some 1.5]); b (eq [1] [1]); b (lt [2] [1]); print_int (cmp "b" "a")
"#,
        "5221aabba1a2b1123ttf1",
    );
}

#[test]
fn adr0286_i2_compare_of_nan() {
    assert_prints(
        r#"let () =
  print_int (compare [nan] [nan]); print_int (compare nan nan);
  print_int (compare nan neg_infinity); print_int (compare neg_infinity nan);
  print_int (compare (Some nan) (Some 1.0)); print_int (compare 0.0 (-0.0))
"#,
        "00-11-10",
    );
}

#[test]
fn adr0286_i3_strings_and_lists_are_in_dictionary_order() {
    assert_prints(
        r#"let () =
  b (dyn "" < dyn "a"); b (dyn "a" < dyn "ab"); b (dyn "ab" < dyn "b"); b (dyn "a" >= dyn "ab");
  b ("\xff" > dyn "a"); b ([1; 2] < [1; 3]); b ([1] < [1; 0]); b ([] < [0]); b ((2, 1) < (1, 3));
  b ([|9|] < [|1; 1|]); b (Some max_int > Some 1); b ([max_int] < [1]); b ([min_int] < [1]);
  print_int (compare [1; 3] [1; 2]); print_int (compare [1] [1; 2]); print_int (compare (Some 1) None);
  print_int (compare 1.5 2.5); print_int (compare true false)
"#,
        "tttfttttfttft1-11-11",
    );
}

/// A value of the type `v` of [`RANDOM`].
#[derive(Clone, Debug)]
enum V {
    M,
    K,
    I(i64),
    F(f64),
    S(String),
    L(Vec<V>),
    P(Box<V>, Box<V>),
}

/// The constructors are not in the order of the ranks: `K` comes after some with arguments.
const RANDOM: &str = r#"type v = M | I of int | F of float | S of string | K | L of v list | P of v * v
let order x y = if x = y then "=" else if x < y then "<" else if x > y then ">" else "u"
let check x y =
  let c = compare x y in
  print_string (if c < 0 then "<" else if c > 0 then ">" else "=");
  print_string (order x y);
  b ((x <> y) = not (x = y));
  b ((x <= y) = (x < y || x = y));
  b ((x >= y) = (x > y || x = y))
"#;

struct Random(u64);

impl Random {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }

    fn float(&mut self) -> f64 {
        [
            0.0,
            -0.0,
            1.5,
            -1.5,
            -2.5,
            1e300,
            f64::NAN,
            f64::NEG_INFINITY,
        ][self.next(8) as usize]
    }

    fn value(&mut self, depth: u32) -> V {
        match self.next(if depth == 0 { 5 } else { 9 }) {
            0 => V::M,
            1 => V::K,
            2 => {
                let big = [i64::MAX >> 1, i64::MIN >> 1, -1, 0, 1, 7];
                V::I(big[self.next(6) as usize])
            }
            3 => V::F(self.float()),
            4 => V::S(["", "a", "ab", "b", "\u{e9}"][self.next(5) as usize].to_owned()),
            5 | 6 => {
                let n = self.next(4);
                V::L((0..n).map(|_| self.value(depth - 1)).collect())
            }
            _ => V::P(
                Box::new(self.value(depth - 1)),
                Box::new(self.value(depth - 1)),
            ),
        }
    }
}

fn float_text(f: f64) -> String {
    if f.is_nan() {
        "nan".to_owned()
    } else if f.is_infinite() {
        "neg_infinity".to_owned()
    } else {
        format!("({f:?})")
    }
}

impl V {
    fn text(&self) -> String {
        match self {
            V::M => "M".to_owned(),
            V::K => "K".to_owned(),
            V::I(i) => format!("I ({i})"),
            V::F(f) => format!("F {}", float_text(*f)),
            V::S(s) => format!("S \"{s}\""),
            V::L(vs) => {
                let items: Vec<String> = vs.iter().map(V::text).collect();
                format!("L [{}]", items.join("; "))
            }
            V::P(x, y) => format!("P ({}, {})", x.text(), y.text()),
        }
    }

    fn rank(&self) -> u8 {
        match self {
            V::M => 0,
            V::K => 1,
            V::I(_) => 2,
            V::F(_) => 3,
            V::S(_) => 4,
            V::L(_) => 5,
            V::P(..) => 6,
        }
    }

    /// The order of OCaml. `None` when a `nan` that is reached has no order; with `total`, it is
    /// equal to itself and before every other number.
    fn order(&self, other: &V, total: bool) -> Option<Ordering> {
        match (self, other) {
            (V::I(a), V::I(b)) => Some(a.cmp(b)),
            (V::F(a), V::F(b)) => float_order(*a, *b, total),
            (V::S(a), V::S(b)) => Some(a.as_bytes().cmp(b.as_bytes())),
            (V::L(a), V::L(b)) => {
                for (x, y) in a.iter().zip(b) {
                    match x.order(y, total) {
                        Some(Ordering::Equal) => {}
                        other => return other,
                    }
                }
                Some(a.len().cmp(&b.len()))
            }
            (V::P(a, b), V::P(c, d)) => match a.order(c, total) {
                Some(Ordering::Equal) => b.order(d, total),
                other => other,
            },
            _ => Some(self.rank().cmp(&other.rank())),
        }
    }
}

fn float_order(a: f64, b: f64, total: bool) -> Option<Ordering> {
    match a.partial_cmp(&b) {
        None if total => Some(b.is_nan().cmp(&a.is_nan())),
        order => order,
    }
}

fn sign(order: Option<Ordering>) -> char {
    match order {
        Some(Ordering::Less) => '<',
        Some(Ordering::Equal) => '=',
        Some(Ordering::Greater) => '>',
        None => 'u',
    }
}

/// `check` of every pair of `values`, and what it prints.
fn all_pairs(values: &[String], orders: impl Fn(usize, usize) -> [char; 2]) -> (String, String) {
    let mut expected = String::new();
    for i in 0..values.len() {
        for j in 0..values.len() {
            let [total, partial] = orders(i, j);
            write!(expected, "{total}{partial}ttt").unwrap();
        }
    }
    let source = format!(
        "{RANDOM}let vs = [{}]\nlet () = List.iter (fun x -> List.iter (check x) vs) vs\n",
        values.join("; ")
    );
    (source, expected)
}

#[test]
fn adr0286_i3_random_values_are_in_the_order_of_ocaml() {
    let mut random = Random(286);
    let values: Vec<V> = (0..28).map(|_| random.value(3)).collect();
    let texts: Vec<String> = values.iter().map(V::text).collect();
    let (source, expected) = all_pairs(&texts, |i, j| {
        [true, false].map(|total| sign(values[i].order(&values[j], total)))
    });
    assert_prints(&source, &expected);
}

#[test]
fn adr0286_i2_the_order_of_random_values_is_total() {
    let mut random = Random(2);
    let values: Vec<V> = (0..40).map(|_| random.value(2)).collect();
    let order = |i: usize, j: usize| values[i].order(&values[j], true).unwrap();
    for i in 0..values.len() {
        assert_eq!(order(i, i), Ordering::Equal);
        for j in 0..values.len() {
            assert_eq!(order(i, j), order(j, i).reverse());
            for k in 0..values.len() {
                if order(i, j).is_le() && order(j, k).is_le() {
                    assert!(order(i, k).is_le());
                }
            }
        }
    }
    let list: Vec<String> = values.iter().map(V::text).collect();
    let mut sorted = values.clone();
    sorted.sort_by(|a, b| a.order(b, true).unwrap());
    let sorted: Vec<String> = sorted.iter().map(V::text).collect();
    let source = format!(
        "{RANDOM}let () = print_int (compare (List.sort compare [{}]) [{}])\n",
        list.join("; "),
        sorted.join("; ")
    );
    assert_prints(&source, "0");
}

#[test]
fn adr0286_i4_constructors_are_in_the_order_of_their_type() {
    assert_prints(
        r#"type c = R | G | B
type t = A of int | X | C of string | Y
let p x y = b (x < y); b (y > x); b (compare x y < 0)
let () =
  p R G; p G B; p R B; b (max R B = B); b (B < R);
  p X Y; p Y (A 1); p (A 1) (C ""); p X (C ""); p (A 9) (C ""); p (A 1) (A 2);
  p None (Some 0); p [] [0]; p (Ok 9) (Error 1); p (Either.Left 9) (Either.Right 1); p false true
"#,
        "ttttttttttfttttttttttttttttttttttttttttttttt",
    );
}

#[test]
fn adr0286_i4_the_order_does_not_depend_on_the_file_of_the_type() {
    let color = "type t = White | Black | Gray of int | Red of int\n\
        module Inner = struct type t = Zed | Alpha end\n\
        module Make (X : sig end) = struct type t = Zz | Aa let low = Zz let high = Aa end\n";
    let main = format!(
        "{PRELUDE}module M = Color.Make (struct end)\n\
         let () =\n\
         \x20 b Color.(White < Black); b Color.(Black < Gray 1); b Color.(Gray 2 < Red 1);\n\
         \x20 b Color.Inner.(Zed < Alpha); b (M.low < M.high)\n"
    );
    assert_modules_print(
        &compile_files(&[("main.ml", main.as_str()), ("color.ml", color)]),
        "ttttt",
    );
}

#[test]
fn adr0286_i4_a_constructor_with_two_arities_stops_the_program() {
    let types = "type a = A of int\nlet one : a = A 1\ntype b = A of int * int\n\
        let show : a -> int = function A x -> x\n\
        let one = show one\nlet two = A (1, 2)\nlet () = print_int one\n";
    // Only a comparison of such a value stops the program.
    let other = format!("{types}let () = print_string (if [2] = [2] then \"t\" else \"f\")\n");
    assert_modules_print(&compile(&other), "1t");
    let order = format!("{types}let () = print_string (if two < A (1, 3) then \"t\" else \"f\")\n");
    assert_e2e_stops_after(
        &compile(&order),
        "1compare: types of a module declare `A` with different numbers of arguments\n",
    );
}

#[test]
fn adr0286_i4_a_pattern_without_the_arguments_is_no_other_constructor() {
    assert_prints(
        r#"type t = N of int * int | L
let n = function N _ -> 1 | L -> 0
let () = print_int (n (N (1, 2))); b (N (1, 2) = N (1, 2)); b (N (1, 2) < N (1, 3)); b (L < N (0, 0))
"#,
        "1ttt",
    );
}

#[test]
fn adr0286_i5_functions_are_not_compared() {
    assert_prints(
        r#"let id x = x
let k = 2
let add x = x + k
let () =
  t (fun () -> b ((fun x -> x) = (fun x -> x)));
  t (fun () -> b ((1, fun x -> x) = (2, fun x -> x)));
  t (fun () -> b ((1, fun x -> x) = (1, fun x -> x)));
  t (fun () -> b ((1, fun x -> x) < (2, fun x -> x)));
  t (fun () -> print_int (compare id add));
  let l = [id] in
  t (fun () -> b (l = l));
  t (fun () -> print_int (compare l l));
  t (fun () -> print_int (compare id id))
"#,
        "IfItII00",
    );
}

#[test]
fn adr0286_i6_long_lists_do_not_use_the_stack() {
    assert_prints(
        r#"let make n = List.init n (fun i -> i)
let () =
  b (make 1000000 = make 1000000); print_int (compare (make 1000000) (make 1000001));
  b (Array.make 1000000 (Some 1) = Array.make 1000000 (Some 1))
"#,
        "t-1t",
    );
}

#[test]
fn adr0286_i7_physical_equality() {
    assert_prints(
        r#"type c = R | G | N of int
let f a b = a == b
let () =
  let l = [1] in
  b (l == l); b (ref 1 == ref 1); b (Some (dyn "a") == Some (dyn "a"));
  b (R == R); b (R == G); b (R != G); b (R != R); b (f R R); b (f G R); b (f (N 1) R);
  b (f [] []); b (f None None); b (f 1 1); b (f 1 2); b (1 != 2); b (f Not_found Not_found);
  let r = ref 1 in b (f r r); b (r != r); b (Repr.phys_equal R R)
"#,
        "tfftftftfftttftttft",
    );
}

#[test]
fn adr0286_i7_compare_and_set_finds_a_constructor_without_arguments() {
    assert_prints(
        r#"type s = Idle | Busy
let () =
  let a = Atomic.make None in
  b (Atomic.compare_and_set a None (Some 1)); b (Atomic.compare_and_set a None (Some 2));
  let s = Atomic.make Idle in
  b (Atomic.compare_and_set s Idle Busy); b (Atomic.compare_and_set s Idle Busy);
  b (Atomic.compare_and_set s Busy Idle);
  let l = Atomic.make [] in b (Atomic.compare_and_set l [] [1]);
  let n = Atomic.make 1 in b (Atomic.compare_and_set n 1 2); b (Atomic.compare_and_set n 1 3);
  let r = ref 1 in let c = Atomic.make r in
  b (Atomic.compare_and_set c (ref 1) r); b (Atomic.compare_and_set c r (ref 2))
"#,
        "tftftttfft",
    );
}

#[test]
fn adr0286_i8_indices_outside_an_array_raise() {
    assert_prints(
        r#"let get a i = try print_int a.(i) with Invalid_argument m -> print_string (m ^ ";")
let set a i = try a.(i) <- 9 with Invalid_argument m -> print_string (m ^ ";")
let () =
  let a = [|7|] in
  get a 0; get a 1; get a (-1); get a max_int; get a min_int; get [||] 0;
  set a 1; set a (-1); print_int a.(0); set a 0; print_int a.(0);
  let s = Array.make 3 1.5 in s.(2) <- 2.5; b (s.(2) = 2.5);
  let m = Array.make_matrix 2 2 0 in m.(1).(0) <- 5; print_int m.(1).(0); print_int m.(0).(0)
"#,
        "7index out of bounds;index out of bounds;index out of bounds;index out of bounds;index out of bounds;index out of bounds;index out of bounds;79t50",
    );
}

/// ADR 0286 keeps the order `a`, `i`, `v`; OCaml has no rule for it.
#[test]
fn adr0286_i8_the_array_comes_before_the_index_and_the_value() {
    let source = "let p s x = print_string s; x\n\
        let a = [|1; 2|]\n\
        let () =\n\
        \x20 (p \"a\" a).(p \"i\" 0) <- p \"v\" 3;\n\
        \x20 print_int (p \"a\" a).(p \"i\" 0);\n\
        \x20 try (p \"a\" a).(p \"i\" 2) <- p \"v\" 3 with Invalid_argument _ -> print_string \"I\"\n";
    assert_modules_print(&compile(source), "aivai3aivI");
}

#[test]
fn adr0286_i9_programs_that_do_not_need_the_functions_have_none() {
    for source in [
        "let () = print_int 1\n",
        "let f x = x = 1\nlet () = if f 1 then print_int 1\n",
        "let f x = 'a' <= x\nlet () = if f 'a' then print_int 1\n",
        "let f x y = x + 1 < y\nlet () = if f 1 2 then print_int 1\n",
        "let f x = x < 1.5\nlet () = if f 1.0 then print_int 1\n",
        "let f s = s = \"a\" || s <> \"b\"\nlet () = if f \"a\" then print_int 1\n",
    ] {
        assert!(!has_comparison_functions(source), "{source}");
    }
    assert!(has_comparison_functions(
        "let f x y = x = y\nlet () = if f 1 2 then print_int 1\n"
    ));
}

#[test]
fn adr0286_i10_one_function_compares_values_of_every_type() {
    assert_prints(
        r#"let f a b = a = b
let lt a b = a < b
let ap g x y = g x y
type _ k = I : int k | S : string k | F : float k
let eq : type a. a k -> a -> a -> bool = fun k x y ->
  match k with I -> x + 1 = y + 1 | S -> x = y | F -> x < y
let () =
  b (f 1 1); b (f (Some 1) (Some 1)); b (f [1] [2]); b (f "a" (dyn "a")); b (f max_int max_int);
  b (f 1.5 1.5); b (ap f "a" (dyn "a")); b (ap f 1 2); b (ap f (Some 1.5) (Some 1.5));
  b (lt 1 2); b (lt (-1.5) (-2.5)); b (lt (-2.5) (-1.5)); b (lt min_int max_int);
  b (eq I 1 1); b (eq S "ab" (dyn "ab")); b (eq S "a" "b"); b (eq F (-2.5) (-1.5))
"#,
        "ttfttttfttfttttft",
    );
}

/// The parameters are not boxed, because every call passes an integer, or a float.
#[test]
fn adr0286_i1_parameters_that_are_not_boxed() {
    assert_prints(
        r#"let rec sum i n acc = if i > n then acc else sum (i + 1) n (acc + i)
let rec up x y = if x < y then up (x +. 1.0) y else x
let () = print_int (sum 1 10 0); print_int (int_of_float (up 0.5 3.0))
"#,
        "553",
    );
}

#[test]
fn adr0286_i11_floats_whose_type_is_not_known() {
    assert_prints(
        r#"let f a b = compare a b
let g a b = a < b
let e a b = a = b
let () =
  print_int (f (-1.5) (-2.5)); b (g (-1.5) (-2.5));
  b (min (-2.5) (-1.5) < -2.0); b (max (-2.5) (-1.5) > -2.0);
  b ((1, 2.5) = (1, 2.5)); b ([1.5] = [1.5]); b ([|1.5|] = [|1.5|]);
  b (e 0.0 (-0.0)); b (e nan nan);
  List.iter (fun x -> print_int (int_of_float (x *. 4.0)); print_string " ")
    (List.sort compare [2.5; -1.5; 0.5; -3.5; 10.25]);
  print_int (Float.compare (-1.5) (-2.5)); b (Float.equal 0.0 (-0.0))
"#,
        "1fttttttf-14 -6 2 10 41 1t",
    );
}

#[test]
fn adr0286_i11_the_way_of_a_float_does_not_change_the_result() {
    let floats = [
        0.0,
        -0.0,
        1.5,
        -1.5,
        -2.5,
        1e300,
        -1e-300,
        f64::NAN,
        f64::NEG_INFINITY,
    ];
    let texts: Vec<String> = floats.iter().map(|f| float_text(*f)).collect();
    let mut expected = String::new();
    for a in floats {
        for b in floats {
            let known = sign(a.partial_cmp(&b));
            write!(
                expected,
                "{}{}",
                sign(float_order(a, b, true)),
                known.to_string().repeat(7)
            )
            .unwrap();
        }
    }
    let source = format!(
        r#"type r = {{ v : float; mutable m : float }}
type w = W of float
let known x y =
  if x +. 0.0 = y then "=" else if x < y +. 0.0 then "<" else if x > y +. 0.0 then ">" else "u"
let order x y = if x = y then "=" else if x < y then "<" else if x > y then ">" else "u"
let check x y =
  let c = compare x y in
  print_string (if c < 0 then "<" else if c > 0 then ">" else "=");
  print_string (known x y); print_string (order x y);
  let r = {{ v = x; m = y }} in print_string (order r.v r.m);
  let (W p), (W q) = W x, W y in print_string (order p q);
  let c = ref x and d = ref y in print_string (order !c !d);
  let a = [|x; y|] in print_string (order a.(0) a.(1));
  let k () = x and l () = y in print_string (order (k ()) (l ()))
let vs = [{}]
let () = List.iter (fun x -> List.iter (check x) vs) vs
"#,
        texts.join("; ")
    );
    assert_prints(&source, &expected);
}
