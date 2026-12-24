//! ADR 0285: the bindings at the top level of an OCaml program run once, in the order written.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid::{
    CompileOptions, EmitKind, TargetTriple, compile_frontend_core, link_frontend_modules,
};
use mimoid_lang_common::cli::{SourceText, compile_program};
use mimoid_lang_common::harness::{
    assert_e2e_without_and_with_optimization, assert_wasip1, outputs_wasm_and_native,
    run_wasm_and_native,
};
use mimoid_ocaml::files::export_functions;
use mimoid_ocaml::lower::FRONTEND;
use std::process::{Command, Output};

fn sources(files: &[(&str, &str)]) -> Vec<SourceText> {
    files
        .iter()
        .map(|(path, text)| SourceText::utf8(path, *text))
        .collect()
}

fn compile(files: &[(&str, &str)]) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &sources(files)).expect("compile OCaml")
}

fn assert_prints(files: &[(&str, &str)], expected: &str) {
    let mods = compile(files);
    assert_e2e_without_and_with_optimization(&mods, expected);
    assert_wasip1(&mods, expected);
}

fn assert_main_prints(source: &str, expected: &str) {
    assert_prints(&[("main.ml", source)], expected);
}

/// A file needs no `main`: OCaml runs its bindings and ends (ADR 0285, section 7).
#[test]
fn adr0285_i1_a_file_of_definitions_ends_normally() {
    // Not on wasm32-wasip1: the harness needs a program that imports a host function.
    let mods = compile(&[("main.ml", "let f x = x + 1\n")]);
    assert_e2e_without_and_with_optimization(&mods, "");
}

#[test]
fn adr0285_i1_bindings_run_in_order() {
    assert_main_prints(
        "let () = print_int 1\nlet () = print_int 2\nlet x = print_int 3; 5\nlet _ = print_int 4\n\
         let () = print_int 5\n",
        "12345",
    );
    assert_main_prints(
        "print_int 1;; print_int 2;;\nlet x = 3\n;; print_int x",
        "123",
    );
    assert_main_prints(
        "let x = 1\nlet () = print_int x\nlet x = x + 1\nlet () = print_int x\n",
        "12",
    );
    assert_main_prints(
        "let a = print_int 1; 1 and b = print_int 2; 2\nlet _, _ = (print_int 3; a), b\n",
        "123",
    );
    let many = "let () = incr r\n".repeat(500);
    assert_main_prints(
        &format!("let r = ref 0\n{many}let () = print_int !r\n"),
        "500",
    );
}

#[test]
fn adr0285_i1_patterns_bind_what_one_evaluation_gives() {
    assert_main_prints(
        "let (a, b) = (print_int 1; 1, 2)\nlet () = print_int a; print_int b\n",
        "112",
    );
    assert_main_prints(
        "type t = { x : int; y : int list }\nlet { x; y = p :: _ as q } = { x = 1; y = [2; 3] }\n\
         let (a, b, c, d, e) = (4, 5, 6, 7, 8)\nlet (n : int) = 9\nlet [@warning \"-8\"] (Some f) = Some (fun x -> x + a)\n\
         let () = print_int x; print_int p; print_int (List.length q);\n\
           print_int a; print_int b; print_int c; print_int d; print_int e; print_int n; print_int (f 1)\n",
        "1224567895",
    );
}

#[test]
fn adr0285_i2_values_are_shared() {
    assert_main_prints(
        "let r = ref 0\nlet f () = incr r; incr r\nlet () = f ()\nlet () = print_int !r\n",
        "2",
    );
    assert_main_prints(
        "let next = let c = ref 0 in fun () -> incr c; !c\n\
         let () = print_int (next ()); print_int (next ()); print_int (next ())\n",
        "123",
    );
    assert_main_prints(
        "let a = Array.make 3 0\nlet () = a.(1) <- 7\nlet () = print_int a.(1)\n",
        "7",
    );
}

#[test]
fn adr0285_i2_values_of_a_let_rec_may_contain_one_another() {
    assert_main_prints(
        "let rec xs = 1 :: ys and ys = 2 :: xs\n\
         let rec zs = 7 :: zs\n\
         let () = match xs with\n  | a :: b :: c :: _ -> print_int a; print_int b; print_int c\n  | _ -> ()\n\
         let () = match zs with a :: b :: _ -> print_int a; print_int b | _ -> ()\n",
        "12177",
    );
    assert_main_prints(
        "let rec even = fun n -> n = 0 || odd (n - 1) and odd n = n <> 0 && even (n - 1)\n\
         let rec twice f = go f and go = fun f x -> f (f x)\n\
         let () = print_string (if even 10 then \"y\" else \"n\"); print_int (twice (fun x -> x * 3) 2)\n",
        "y18",
    );
}

#[test]
fn adr0285_i3_nested_modules_run_in_place() {
    assert_main_prints(
        "let () = print_int 1\n\
         module M = struct let () = print_int 2 let r = ref 3 module N = struct let () = print_int 3 end end\n\
         let () = print_int 4; incr M.r\n\
         include struct let y = print_int 5; 6 end\n\
         module A = M\nopen M\n\
         let () = print_int y; print_int !A.r; print_int !r\n",
        "12345644",
    );
}

#[test]
fn adr0285_i4_each_functor_application_has_its_own_values() {
    assert_main_prints(
        "module type S = sig val n : int end\n\
         module F (X : S) = struct let () = print_string \"a\" let r = ref X.n end\n\
         module One = struct let n = 1 end\n\
         module A = F (One)\nlet () = print_string \"-\"\nmodule B = F (struct let n = 2 end)\n\
         let () = A.r := 9; print_int !A.r; print_int !B.r\n",
        "a-a92",
    );
}

#[test]
fn adr0285_i5_files_run_after_the_files_they_use() {
    let a = ("a.ml", "let () = print_string \"A\"\nlet x = 1\n");
    let b = ("b.ml", "let () = print_string \"B\"\nlet y = A.x + 1\n");
    let main = ("main.ml", "let () = print_string \"M\"; print_int B.y\n");
    assert_prints(&[main, b, a], "ABM2");
    assert_prints(&[main, a, b], "ABM2");
    // Nothing uses `a.ml`; the entry has no expression of its own.
    assert_prints(&[("main.ml", "let f x = x\n"), a], "A");
    // The entry is not last when another file uses it.
    let c = ("c.ml", "let () = print_int Main.f\n");
    assert_prints(&[("main.ml", "let f = print_string \"M\"; 1\n"), c], "M1");
}

#[test]
fn adr0285_i6_the_order_of_dependencies_on_the_command_line_does_not_matter() {
    fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
        if items.is_empty() {
            return vec![Vec::new()];
        }
        let mut out = Vec::new();
        for (k, first) in items.iter().enumerate() {
            let mut rest = items.to_vec();
            rest.remove(k);
            for mut p in permutations(&rest) {
                p.insert(0, *first);
                out.push(p);
            }
        }
        out
    }
    let mut seed = 285_u64;
    let mut random = |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % n
    };
    for case in 0..12 {
        // File `i` may use the files before it, and always uses the last of them, so that the
        // order of the program is the order of the numbers.
        let n = 3 + case % 3;
        let mut texts = vec![String::new(); n];
        for (i, text) in texts.iter_mut().enumerate() {
            let mut sum = i.to_string();
            for j in 0..i {
                if j + 1 == i || random(2) == 0 {
                    sum = match random(3) {
                        0 => format!("{sum} + F{j}.v"),
                        1 => format!("(let open F{j} in {sum} + v)"),
                        _ => format!("(let module M = F{j} in {sum} + M.v)"),
                    };
                }
            }
            *text = format!("let v = {sum}\nlet () = F0.log := {i} :: !F0.log\n");
        }
        texts[0] = "let log = ref [0]\nlet v = 1\n".to_owned();
        texts[n - 1].push_str("let () = List.iter print_int (List.rev !F0.log); print_int v\n");
        let names: Vec<String> = (0..n).map(|i| format!("f{i}.ml")).collect();
        let mut expected = None;
        for order in permutations(&(0..n - 1).collect::<Vec<_>>()) {
            let files: Vec<(&str, &str)> = [n - 1]
                .into_iter()
                .chain(order)
                .map(|i| (names[i].as_str(), texts[i].as_str()))
                .collect();
            let steps = order_of_init(&compile(&files));
            let first = expected.get_or_insert_with(|| {
                let mods = compile(&files);
                let (wasm, native) = run_wasm_and_native(&mods, false);
                assert_eq!(wasm, native);
                let out = String::from_utf8(native).expect("utf8");
                let digits: String = (0..n).map(|i| i.to_string()).collect();
                assert!(out.starts_with(&digits), "{out}: {texts:?}");
                steps.clone()
            });
            assert_eq!(*first, steps, "{files:?}");
        }
    }
}

/// The files of a program in the order they run: the entry calls one function for each.
fn order_of_init(mods: &[FrontendCoreModule]) -> Vec<String> {
    let init = mods
        .iter()
        .flat_map(|m| &m.funcs)
        .find(|f| f.name.ends_with("_program_init__1once"))
        .expect("the function that runs the program");
    let text = format!("{:?}", init.body);
    text.split("func: \"")
        .skip(1)
        .map(|s| s.split("__").next().unwrap_or_default().to_owned())
        .collect()
}

#[test]
fn adr0285_i7_an_exception_stops_the_initialization() {
    let mods = compile(&[(
        "main.ml",
        "let () = print_string \"a\"\nlet x = if Sys.word_size = 64 then failwith \"e\" else 1\nlet () = print_string \"b\"\n",
    )]);
    for out in outputs_wasm_and_native(&mods) {
        assert!(!out.status.success(), "{out:?}");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(text.starts_with('a') && !text.contains('b'), "{text}");
    }
}

#[test]
fn adr0285_i8_library_values_are_kept_only_when_used() {
    let has_printers = |source: &str| {
        compile(&[("main.ml", source)])
            .iter()
            .flat_map(|m| &m.funcs)
            .any(|f| f.name == "Printexc__printers")
    };
    assert!(!has_printers("let () = print_int 1\n"));
    assert!(has_printers(
        "let () = Printexc.register_printer (fun _ -> None)\n"
    ));
    assert_main_prints(
        "let () = Format.fprintf Format.str_formatter \"%s\" \"ab\"\n\
         let () = Format.pp_print_string Format.str_formatter \"c\"\n\
         let () = print_string (Format.flush_str_formatter ()); print_string (Format.flush_str_formatter ())\n",
        "abc",
    );
}

/// Link the program as a library with the C program `c_src`, and run it. `None` on a host that
/// has no native target.
fn run_from_c(mods: &[FrontendCoreModule], name: &str, c_src: &str) -> Option<Output> {
    let target = if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        TargetTriple::Aarch64AppleDarwin
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        TargetTriple::Aarch64UnknownLinuxGnu
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        TargetTriple::X86_64UnknownLinuxGnu
    } else {
        return None;
    };
    let linked = link_frontend_modules(mods).expect("link");
    let options = CompileOptions {
        target,
        emit: EmitKind::StaticLib,
        ..CompileOptions::default()
    };
    let lib = compile_frontend_core(&linked, &options).expect("compile native lib");
    let dir = std::env::temp_dir().join(format!(
        "mimoid_ocaml_adr0285_{name}_{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("mkdir");
    let (lib_path, c_path, exe) = (dir.join("lib.a"), dir.join("main.c"), dir.join("main"));
    std::fs::write(&lib_path, &lib.artifact).expect("write lib");
    std::fs::write(&c_path, c_src).expect("write c");
    let cc = Command::new("cc")
        .args([&c_path, &lib_path])
        .arg("-o")
        .arg(&exe)
        .output()
        .expect("cc");
    assert!(cc.status.success(), "{cc:?}");
    let run = Command::new(&exe).output().expect("run");
    let _ = std::fs::remove_dir_all(&dir);
    Some(run)
}

#[test]
fn adr0285_i9_libraries_initialize_on_the_first_call() {
    let sources = sources(&[
        (
            "lib.ml",
            "let count = ref 0\nlet () = count := !count + 1 + Dep.one\n\
             let read d = !count + d\nlet twice d = read (read d)\nlet () = count := twice !count\n",
        ),
        ("dep.ml", "let one = 1\n"),
    ]);
    let mut mods = compile_program(&FRONTEND, &sources).expect("compile");
    let missing = export_functions(&sources, &mut mods.clone(), &["Lib__none".to_owned()]);
    assert!(missing.is_err());
    let exports = ["Lib__read".to_owned(), "Lib__twice".to_owned()];
    export_functions(&sources, &mut mods, &exports).expect("export");
    let c_src = r#"#include <stdint.h>
#include <stdio.h>
extern int64_t Lib__read(int64_t);
extern int64_t Lib__twice(int64_t);
/* A value of no known type is a tagged integer. */
#define VAL(n) (((int64_t)(n) << 1) | 1)
int main(void) {
    int64_t a = Lib__twice(VAL(1)) >> 1;
    int64_t b = Lib__read(VAL(1)) >> 1;
    printf("%lld %lld\n", (long long)a, (long long)b);
    return 0;
}
"#;
    // `count` is 2, then 2 + 2 + 2 = 6: `twice 1` is 13 and `read 1` is 7.
    if let Some(run) = run_from_c(&mods, "export", c_src) {
        assert_eq!(String::from_utf8_lossy(&run.stdout), "13 7\n", "{run:?}");
    }
}

#[test]
fn adr0285_i9_an_initialization_that_raises_runs_again() {
    let mods = compile(&[(
        "main.ml",
        "let n = ref 0\nlet () = incr n; if !n < 2 then failwith \"first\"\nlet () = n := !n + 40; if !n <> 42 then failwith \"second\"\n",
    )]);
    let c_src = r#"#include <stdint.h>
#include <stdio.h>
extern int64_t mimoid_entry(void);
extern void __mimoid_set_host_ctx(void *user_data, void *dispatch_fn);
/* The entry writes the text of an exception to the channel 2 (ADR 0279). */
static int64_t host(void *ctx, int64_t op, const int64_t *argv, int64_t argc, int64_t *cost, int64_t *err) {
    const uint8_t *text = (const uint8_t *)(uintptr_t)argv[argc == 3];
    (void)ctx, (void)op;
    *cost = *err = 0;
    fwrite(text + 16, 1, *(const uint32_t *)(text + 8), stdout);
    return 0;
}
int main(void) {
    __mimoid_set_host_ctx(NULL, (void *)host);
    int64_t a = mimoid_entry();
    int64_t b = mimoid_entry();
    int64_t c = mimoid_entry();
    printf("|%lld %lld %lld\n", (long long)a, (long long)b, (long long)c);
    return 0;
}
"#;
    if let Some(run) = run_from_c(&mods, "again", c_src) {
        let out = String::from_utf8_lossy(&run.stdout).into_owned();
        let expected = "Fatal error: exception Failure(\"first\")\n|2 0 0\n";
        assert_eq!(out, expected, "{run:?}");
    }
}

#[test]
fn adr0285_i10_names_refer_to_earlier_bindings() {
    assert_main_prints(
        "let g () = max 1 2\nlet max _ _ = 9\nlet () = print_int (g ()); print_int (max 1 2)\n",
        "29",
    );
    assert_main_prints(
        "module M = struct let g () = max 1 2 let max _ _ = 9 end\nlet () = print_int (M.g ())\n",
        "2",
    );
    // An enclosing module shows only what is written before the inner one.
    assert_main_prints(
        "let v = 1\nmodule M = struct let w = v module N = struct let u = v end let v = 5 let t = v end\n\
         let v = 2\nlet () = print_int M.w; print_int M.N.u; print_int M.t; print_int v\n",
        "1152",
    );
    assert_main_prints("let () = print_int (List.assoc 1 [(1, 4)])\n", "4");
    assert_main_prints(
        "module S = Set.Make (struct type t = int let compare = compare end)\n\
         let () = print_int (S.cardinal (S.add 1 (S.add 1 S.empty)))\n",
        "1",
    );
    // The body of a functor sees what is written before the functor.
    assert_main_prints(
        "let k = 1\nmodule F (X : sig val n : int end) = struct let r = X.n + k end\nlet k = 100\n\
         module A = F (struct let n = k end)\nlet () = print_int A.r\n",
        "101",
    );
    assert_main_prints(
        "let rec e n = if n = 0 then 1 else o (n - 1) and o n = if n = 0 then 0 else e (n - 1)\n\
         let () = print_int (e 10); print_int (o 10)\n",
        "10",
    );
}

#[test]
fn adr0285_i10_open_and_include_are_steps_of_the_order() {
    let a = ("a.ml", "let v = 2\nlet f x = x + v\n");
    assert_prints(
        &[
            (
                "main.ml",
                "let v = 1\nlet () = print_int v\nopen A\nlet () = print_int v\nlet v = 3\nlet () = print_int v\n",
            ),
            a,
        ],
        "123",
    );
    assert_prints(
        &[
            (
                "main.ml",
                "let v = 1\nmodule M = struct let u = v include A let t = v let v = 4 end\n\
                 let () = print_int M.u; print_int M.t; print_int M.v; print_int v; print_int (M.f 1)\n",
            ),
            a,
        ],
        "12413",
    );
    // The functor of another file sees the values of its own file.
    assert_prints(
        &[
            (
                "main.ml",
                "let v = 50\nmodule R = B.F (struct let n = v end)\nlet () = print_int R.r\n",
            ),
            (
                "b.ml",
                "open A\nlet w = v\nmodule F (X : sig val n : int end) = struct let r = X.n + w + v end\nlet w = 1000\n",
            ),
            a,
        ],
        "54",
    );
}

#[test]
fn adr0285_i11_cyclic_files_are_an_error() {
    let main = ("main.ml", "let () = print_int A.x\n");
    let error = |files: &[(&str, &str)]| {
        compile_program(&FRONTEND, &sources(files)).expect_err("the files use one another")
    };
    let a = ("a.ml", "let x = 1\nlet y () = B.y ()\n");
    let b = ("b.ml", "let y () = A.x\n");
    let message = "cyclic dependency between files: a.ml -> b.ml -> a.ml";
    assert_eq!(error(&[main, a, b]), message);
    assert_eq!(
        error(&[main, b, a]),
        "cyclic dependency between files: b.ml -> a.ml -> b.ml"
    );
    // A module, a functor parameter or a constructor with the name of a file is not the file.
    let uses_a = ("b.ml", "let () = print_int A.x\nlet y = 3\n");
    for text in [
        "module B = struct let y = 1 end\nlet x = B.y\n",
        "module F (B : sig val y : int end) = struct let r = B.y end\nlet x = 1\n",
        "type t = B\nlet x = match B with B -> 1\n",
        "let x = let module B = struct let y = 1 end in B.y\n",
    ] {
        assert_prints(&[main, ("a.ml", text), uses_a], "11");
    }
    // The module on the right is the file: it is not declared yet.
    let alias = ("a.ml", "module B = B\nlet x = B.y ()\n");
    assert_eq!(error(&[main, alias, b]), message);
}
