//! ADR 0166: instances in `HaskellInterface` and calls with dictionaries from outside.

use mimoid::frontend_ir::{
    CycleMode, FrontendCoreModule, FrontendExpr, FrontendValType, IntKind, PrimOp,
    wrap_thunk_boundary,
};
use mimoid_hs::program::{
    HaskellCompileOptions, HaskellCompileOutput, HaskellDict, HaskellDictError,
    compile_program_with_options,
};
use mimoid_hs::types::{Pred, Ty, list, tapp, tcon, tuple};
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::assert_e2e_wasm_and_native;
use mimoid_lang_common::ir::{
    if_else, int, make_mimoid_entry, rt_putstr, rt_putstr_host_effect, simple_fn, unit,
};
use std::collections::{BTreeMap, BTreeSet};

fn compile(files: &[(&str, &str)]) -> HaskellCompileOutput {
    let sources: Vec<SourceText> = files
        .iter()
        .map(|(name, code)| SourceText::utf8(name, *code))
        .collect();
    compile_program_with_options(&sources, &HaskellCompileOptions::default())
        .expect("the program should compile")
}

fn hs_int() -> Ty {
    tcon("Prelude.Int")
}

fn maybe(t: Ty) -> Ty {
    tapp(tcon("Prelude.Maybe"), t)
}

fn pred(class: &str, ty: Ty) -> Pred {
    Pred::new(class, ty)
}

// -- I1: the dictionaries that the lowering of a Haskell call builds -----------------

type Env<'a> = BTreeMap<&'a str, &'a FrontendExpr>;

/// The dictionary that `e` builds: applications of dictionary functions, whose arguments
/// may be variables bound around the application.
fn dict_of(e: &FrontendExpr, env: &Env<'_>) -> HaskellDict {
    match e {
        FrontendExpr::Var(v) => dict_of(env.get(v.as_str()).expect("a bound dictionary"), env),
        FrontendExpr::Force(inner) => dict_of(inner, env),
        FrontendExpr::Let { .. } | FrontendExpr::LetThunk { .. } => {
            let mut env = env.clone();
            let body = open_lets(e, &mut env);
            dict_of(body, &env)
        }
        FrontendExpr::App { func, args, .. } => HaskellDict {
            core_symbol: public_symbol(func),
            args: args.iter().map(|a| dict_of(a, env)).collect(),
        },
        other => panic!("not a dictionary: {other:?}"),
    }
}

/// The symbol before the export wrappers rename the function.
fn public_symbol(func: &str) -> String {
    func.strip_suffix("__1inner").unwrap_or(func).to_owned()
}

fn open_lets<'a>(mut e: &'a FrontendExpr, env: &mut Env<'a>) -> &'a FrontendExpr {
    loop {
        match e {
            FrontendExpr::Let {
                name, value, body, ..
            }
            | FrontendExpr::LetThunk {
                name, value, body, ..
            } => {
                env.insert(name, value);
                e = body;
            }
            FrontendExpr::Force(inner) => e = inner,
            _ => return e,
        }
    }
}

/// The dictionary that `probe` passes to `callee` in the lowered module.
fn dict_passed(core: &FrontendCoreModule, probe: &str, callee: &str) -> HaskellDict {
    let name = format!("{probe}__1inner");
    let f = core
        .funcs
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("missing {name}"));
    let mut env = Env::new();
    match open_lets(&f.body, &mut env) {
        FrontendExpr::App { func, args, .. } if public_symbol(func) == callee => {
            dict_of(&args[0], &env)
        }
        other => panic!("{probe} does not call {callee}: {other:?}"),
    }
}

#[test]
fn adr0166_i1_resolve_matches_inference() {
    let m = r#"module M (module M) where

import Shapes

data Color = Red | Green deriving (Eq, Ord)

class C a where
  tag :: a -> Int

instance C Int where
  tag _ = 1

instance {-# OVERLAPPING #-} C [Int] where
  tag _ = 2

instance C a => C [a] where
  tag _ = 3

useEq :: Eq a => a -> Int
useEq x = if x == x then 1 else 0

useOrd :: Ord a => a -> Int
useOrd x = if x < x then 1 else 0

useArea :: Area a => a -> Int
useArea x = area x

useFunctor :: Functor f => f Int -> Int
useFunctor x = length [fmap (+ 1) x]

useC :: C a => a -> Int
useC x = tag x

p0 :: Int -> Int
p0 x = useEq x

p1 :: [Int] -> Int
p1 x = useEq x

p2 :: (Maybe [Int], Char) -> Int
p2 x = useEq x

p3 :: Color -> Int
p3 x = useEq x

p4 :: [Color] -> Int
p4 x = useOrd x

p5 :: Square -> Int
p5 x = useArea x

p6 :: [Int] -> Int
p6 x = useFunctor x

p7 :: [Int] -> Int
p7 x = useC x

p8 :: [[Int]] -> Int
p8 x = useC x
"#;
    let shapes = r#"module Shapes where

class Area a where
  area :: a -> Int

data Square = Square Int

instance Area Square where
  area (Square n) = n * n
"#;
    let out = compile(&[("M.hs", m), ("Shapes.hs", shapes)]);
    let color = || tcon("M.Color");
    let ints = || list(hs_int());
    let cases = [
        ("p0", "useEq", "Prelude.Eq", hs_int()),
        ("p1", "useEq", "Prelude.Eq", ints()),
        (
            "p2",
            "useEq",
            "Prelude.Eq",
            tuple(vec![maybe(ints()), tcon("Prelude.Char")]),
        ),
        ("p3", "useEq", "Prelude.Eq", color()),
        ("p4", "useOrd", "Prelude.Ord", list(color())),
        ("p5", "useArea", "Shapes.Area", tcon("Shapes.Square")),
        ("p6", "useFunctor", "Prelude.Functor", tcon("[]")),
        ("p7", "useC", "M.C", ints()),
        ("p8", "useC", "M.C", list(ints())),
    ];
    for (probe, callee, class, ty) in cases {
        let used = dict_passed(&out.core, &format!("M__{probe}"), &format!("M__{callee}"));
        let resolved = out
            .interface
            .resolve_instance(class, std::slice::from_ref(&ty));
        assert_eq!(resolved, Ok(used), "{class} {ty}");
    }

    let shape = |class: &str, ty: &Ty| {
        fn go(d: &HaskellDict) -> String {
            format!("({})", d.args.iter().map(go).collect::<String>())
        }
        go(&out
            .interface
            .resolve_instance(class, std::slice::from_ref(ty))
            .unwrap())
    };
    assert_eq!(shape("Prelude.Eq", &hs_int()), "()");
    assert_eq!(shape("Prelude.Eq", &ints()), "(())");
    assert_eq!(
        shape(
            "Prelude.Eq",
            &tuple(vec![maybe(ints()), tcon("Prelude.Char")])
        ),
        "(((()))())"
    );
    // The pragma of `C [Int]` lets it take the place of `C [a]` (ADR 0221).
    assert_eq!(shape("M.C", &ints()), "()");
    assert_eq!(shape("M.C", &list(ints())), "(())");

    let unmarked = m
        .replace("{-# OVERLAPPING #-} ", "")
        .replace("p7 x = useC x", "p7 _ = 0")
        .replace("p8 x = useC x", "p8 _ = 0");
    let unmarked = compile(&[("M.hs", &unmarked), ("Shapes.hs", shapes)]);
    assert_eq!(
        unmarked.interface.resolve_instance("M.C", &[ints()]),
        Err(HaskellDictError::Overlapping(pred("M.C", ints())))
    );

    // A builtin type may be written without its module.
    assert_eq!(
        out.interface
            .resolve_instance("Prelude.Eq", &[list(tcon("Int"))]),
        out.interface.resolve_instance("Prelude.Eq", &[ints()])
    );
}

// -- I2: calls from outside ----------------------------------------------------------

struct Caller<'a> {
    out: &'a HaskellCompileOutput,
    fresh: usize,
}

impl Caller<'_> {
    fn thunk(&mut self, e: FrontendExpr) -> FrontendExpr {
        self.fresh += 1;
        wrap_thunk_boundary(format!("_ext{}", self.fresh), CycleMode::Blackhole, e)
    }

    fn dict(&mut self, d: &HaskellDict) -> FrontendExpr {
        let args = d
            .args
            .iter()
            .map(|a| {
                let e = self.dict(a);
                self.thunk(e)
            })
            .collect();
        FrontendExpr::App {
            func: d.core_symbol.clone(),
            args,
            is_tail: false,
        }
    }

    /// `name` at the types `at` of its constraints, as a caller of the interface calls it.
    fn call(
        &mut self,
        name: &str,
        at: &[Ty],
        thunk_dicts: bool,
        args: Vec<FrontendExpr>,
    ) -> FrontendExpr {
        let sig = self
            .out
            .interface
            .exports
            .iter()
            .find(|e| e.name == name)
            .unwrap_or_else(|| panic!("missing export {name}"));
        assert_eq!(sig.scheme.preds.len(), at.len(), "constraints of {name}");
        let mut all = Vec::new();
        for (p, ty) in sig.scheme.preds.iter().zip(at) {
            let d = self
                .out
                .interface
                .resolve_instance(&p.class, std::slice::from_ref(ty))
                .unwrap();
            let e = self.dict(&d);
            all.push(if thunk_dicts { self.thunk(e) } else { e });
        }
        all.extend(args);
        FrontendExpr::App {
            func: sig.core_symbol.clone(),
            args: all,
            is_tail: false,
        }
    }
}

fn print_line(e: FrontendExpr, rest: FrontendExpr) -> FrontendExpr {
    let text = FrontendExpr::Prim {
        op: PrimOp::Append,
        kind: IntKind::Unresolved,
        args: vec![
            FrontendExpr::Prim {
                op: PrimOp::IntToStr,
                kind: IntKind::Unresolved,
                args: vec![e],
            },
            FrontendExpr::StrLit("\n".to_owned()),
        ],
    };
    FrontendExpr::Let {
        name: "_printed".to_owned(),
        value: Box::new(rt_putstr(text)),
        body: Box::new(rest),
        purity: None,
    }
}

/// Runs `core` with an entry that prints the integers `lines`.
fn assert_lines(core: &FrontendCoreModule, lines: Vec<FrontendExpr>, expected: &str) {
    let body = lines
        .into_iter()
        .rev()
        .fold(unit(), |rest, e| print_line(e, rest));
    let mut core = core.clone();
    core.funcs
        .push(simple_fn("_ext_main".to_owned(), false, Vec::new(), body));
    core.funcs.push(make_mimoid_entry("_ext_main"));
    core.host_effects.push(rt_putstr_host_effect());
    assert_e2e_wasm_and_native(&[core], expected);
}

#[test]
fn adr0166_i2_external_call_with_dictionary_matches_haskell() {
    let out = compile(&[(
        "M.hs",
        r#"{-# LANGUAGE BangPatterns #-}
module M (module M) where

import qualified Data.ByteString as B

ints :: Int -> [Int]
ints n = [1 .. n]

bytes :: Int -> B.ByteString
bytes n = B.pack (map fromIntegral [1 .. n])

boom :: Int -> Int
boom n = error (show n)

same :: Eq a => a -> a -> Bool
same = (==)

rank :: Ord a => a -> a -> Int
rank x y = if x == y then 0 else if x < y then 1 else 2

partly :: Eq a => a -> a -> Int
partly x = \y -> if x == y then 10 else 20

sized :: Eq a => a -> B.ByteString -> Int
sized x b = if x == x then B.length b else 0

sizedLater :: Eq a => a -> B.ByteString -> Int
sizedLater x = \b -> if x == x then B.length b else 0

both :: (Show b, Eq a) => a -> a -> b -> Int
both x y z = if x == y then length (show z) else 0

lazyLater :: Eq a => a -> Int -> a -> Int
lazyLater x = \_ y -> if x == y then 7 else 8

unusedLater :: Eq a => Int -> a -> Int
unusedLater _ = \y -> if y == y then 9 else 8

strictFirst :: Eq a => a -> Int -> Int
strictFirst x !n = if x == x then n + 1 else 0

here :: Int -> Int
here 0 = if same (3 :: Int) 3 then 1 else 0
here 1 = if same (ints 3) (ints 4) then 1 else 0
here 2 = rank (ints 3) (ints 4)
here 3 = partly (4 :: Int) 4
here 4 = sized (4 :: Int) (bytes 5)
here 5 = sizedLater (4 :: Int) (bytes 6)
here 6 = both (4 :: Int) 4 (ints 3)
here 7 = lazyLater (4 :: Int) (boom 1) 4
here 8 = unusedLater (boom 1) (4 :: Int)
here _ = strictFirst (4 :: Int) 5
"#,
    )]);
    let mut c = Caller {
        out: &out,
        fresh: 0,
    };
    let ints = list(hs_int());
    let mut lines = Vec::new();
    for thunk_dicts in [false, true] {
        let one = [hs_int()];
        let many = std::slice::from_ref(&ints);
        let list_arg = |c: &mut Caller<'_>, n: i64| {
            let e = c.call("ints", &[], false, vec![int(n)]);
            c.thunk(e)
        };
        let to_int = |e| if_else(e, int(1), int(0));

        lines.push(to_int(c.call(
            "same",
            &one,
            thunk_dicts,
            vec![int(3), int(3)],
        )));
        let (a, b) = (list_arg(&mut c, 3), list_arg(&mut c, 4));
        lines.push(to_int(c.call("same", many, thunk_dicts, vec![a, b])));
        let (a, b) = (list_arg(&mut c, 3), list_arg(&mut c, 4));
        lines.push(c.call("rank", many, thunk_dicts, vec![a, b]));
        lines.push(c.call("partly", &one, thunk_dicts, vec![int(4), int(4)]));
        let b = c.call("bytes", &[], false, vec![int(5)]);
        lines.push(c.call("sized", &one, thunk_dicts, vec![int(4), b]));
        let b = c.call("bytes", &[], false, vec![int(6)]);
        lines.push(c.call("sizedLater", &one, thunk_dicts, vec![int(4), b]));
        let z = list_arg(&mut c, 3);
        lines.push(c.call(
            "both",
            &[ints.clone(), hs_int()],
            thunk_dicts,
            vec![int(4), int(4), z],
        ));
        let boom = c.call("boom", &[], false, vec![int(1)]);
        let boom = c.thunk(boom);
        lines.push(c.call("lazyLater", &one, thunk_dicts, vec![int(4), boom, int(4)]));
        let boom = c.call("boom", &[], false, vec![int(1)]);
        let boom = c.thunk(boom);
        lines.push(c.call("unusedLater", &one, thunk_dicts, vec![boom, int(4)]));
        lines.push(c.call("strictFirst", &one, thunk_dicts, vec![int(4), int(5)]));
    }
    let per_round = lines.len() / 2;
    for i in 0..per_round {
        lines.push(c.call("here", &[], false, vec![int(i as i64)]));
    }

    let round = "1\n0\n1\n10\n5\n6\n7\n7\n9\n6\n";
    assert_lines(&out.core, lines, &round.repeat(3));
}

/// The number of parameters of the function `core_symbol`, and which of them are bytes.
fn params_of(core: &FrontendCoreModule, core_symbol: &str) -> (usize, Vec<usize>) {
    let f = core
        .funcs
        .iter()
        .find(|f| f.name == core_symbol)
        .unwrap_or_else(|| panic!("missing {core_symbol}"));
    let bytes = (0..f.param_types.len())
        .filter(|&i| f.param_types[i] == FrontendValType::Bytes)
        .collect();
    (f.params.len(), bytes)
}

/// `files` with `first` moved to the front: its interface describes the exports of `first`,
/// and its symbols are those of a program that lists the same modules in another order.
fn compile_first(files: &[(&str, &str)], first: usize) -> HaskellCompileOutput {
    let mut files = files.to_vec();
    files[..=first].rotate_right(1);
    compile(&files)
}

const MODULE_A: &str = r#"module A (eta, sized, shared, plain) where

import qualified Data.ByteString as B

eta :: Eq a => a -> a -> Bool
eta = (==)

sized :: Eq a => a -> B.ByteString -> Int
sized x = \b -> if x == x then B.length b else 0

shared :: Ord a => a -> a -> Int
shared x = \y -> if x < y then 1 else 2

plain :: Int -> Int -> Int
plain x = \y -> x + y
"#;

/// Imports nothing of `A`, and has a function of the same name with another constraint.
const MODULE_B: &str = r#"module B where

eta :: Eq a => a -> a -> Bool
eta = (==)

shared :: (Show b, Eq a) => a -> a -> b -> Int
shared x y = \z -> if x == y then length (show z) else 0
"#;

/// No function has a constraint.
const MODULE_C: &str = "module C (inc) where\n\ninc :: Int -> Int -> Int\ninc = (+)\n";

#[test]
fn adr0166_i2_every_given_module_follows_the_dictionary_convention() {
    let (a, b, c) = (("A.hs", MODULE_A), ("B.hs", MODULE_B), ("C.hs", MODULE_C));
    // The number of parameters with the dictionaries, and the parameters that are bytes.
    let expected = [
        ("A__eta", 3, vec![]),
        // A frontend passes a `ByteString` in its Haskell representation (ADR 0198).
        ("A__sized", 3, vec![]),
        ("A__shared", 3, vec![]),
        ("A__plain", 2, vec![]),
        ("B__eta", 3, vec![]),
        ("B__shared", 5, vec![]),
        ("C__inc", 2, vec![]),
    ];
    for files in [
        vec![a, b],
        vec![b, a],
        vec![a, c],
        vec![c, a],
        vec![c, b, a],
    ] {
        let core = compile(&files).core;
        let order: Vec<&str> = files.iter().map(|f| f.0).collect();
        for (symbol, count, bytes) in &expected {
            if files.iter().any(|f| f.0[..1] == symbol[..1]) {
                assert_eq!(
                    params_of(&core, symbol),
                    (*count, bytes.clone()),
                    "{symbol} in {order:?}"
                );
            }
        }
    }
}

#[test]
fn adr0166_i2_external_call_into_a_later_module_matches_haskell() {
    let files = [("A.hs", MODULE_A), ("B.hs", MODULE_B)];
    for first in [0, 1] {
        let core = compile_first(&files, first).core;
        // The caller reads the interface of each module from a compilation that puts it first.
        let [out_a, out_b] = [0, 1].map(|m| HaskellCompileOutput {
            interface: compile_first(&files, m).interface,
            core: core.clone(),
            ffi: None,
        });
        let one = [hs_int()];
        let to_int = |e| if_else(e, int(1), int(0));
        let mut a = Caller {
            out: &out_a,
            fresh: 0,
        };
        let mut lines = vec![
            to_int(a.call("eta", &one, true, vec![int(3), int(3)])),
            a.call("shared", &one, true, vec![int(3), int(4)]),
            a.call("plain", &[], true, vec![int(3), int(4)]),
        ];
        let mut b = Caller {
            out: &out_b,
            fresh: 100,
        };
        lines.push(to_int(b.call("eta", &one, true, vec![int(3), int(4)])));
        lines.push(b.call(
            "shared",
            &[hs_int(), hs_int()],
            true,
            vec![int(3), int(3), int(12345)],
        ));
        assert_lines(&core, lines, "1\n1\n7\n0\n5\n");
    }
}

/// A module with `main` first makes the program an executable, whose functions have no export
/// wrappers. In another place it changes nothing.
#[test]
fn adr0166_i2_main_module_turns_the_convention_off_only_as_the_entry() {
    let main = (
        "Main.hs",
        "module Main where\n\nimport B\n\nmain :: IO ()\nmain = print (eta 'a' 'a')\n",
    );
    let b = ("B.hs", MODULE_B);
    assert_eq!(params_of(&compile(&[main, b]).core, "B__eta").0, 1);
    assert_eq!(params_of(&compile(&[b, main]).core, "B__eta").0, 3);
}

/// The convention is for the modules that the caller passes: `sort`, whose definition names no
/// argument, still takes its dictionary only, wherever the module that imports it is.
#[test]
fn adr0166_i2_i6_library_functions_are_not_rewritten() {
    let sorted = (
        "S.hs",
        "module S (sorted) where\n\nimport Data.List (sort)\n\nsorted :: Ord a => [a] -> [a]\nsorted = sort\n",
    );
    let c = ("C.hs", MODULE_C);
    for files in [[sorted, c], [c, sorted]] {
        let core = compile(&files).core;
        assert_eq!(params_of(&core, "S__sorted").0, 2);
        assert_eq!(params_of(&core, "Data__List__sort").0, 1);
    }
}

// -- I3, I4: errors ------------------------------------------------------------------

#[test]
fn adr0166_i3_i4_errors_name_the_failing_predicate() {
    let i = compile(&[(
        "M.hs",
        "module M (Color(..), Shape(..)) where\n\ndata Color = Red\n\ndata Shape = Dot\n",
    )])
    .interface;
    let (color, shape) = (tcon("M.Color"), tcon("M.Shape"));
    let missing = |class: &str, ty: &Ty| Err(HaskellDictError::NoInstance(pred(class, ty.clone())));
    let open = |class: &str, ty: &Ty| Err(HaskellDictError::OpenType(pred(class, ty.clone())));

    // I3: the first constraint that has no instance, depth first in context order.
    assert_eq!(
        i.resolve_instance("Prelude.Eq", &[list(color.clone())]),
        missing("Prelude.Eq", &color)
    );
    let pair = tuple(vec![color.clone(), shape.clone()]);
    assert_eq!(
        i.resolve_instance("Prelude.Eq", std::slice::from_ref(&pair)),
        missing("Prelude.Eq", &color)
    );
    let deep_first = tuple(vec![list(maybe(shape.clone())), color.clone()]);
    assert_eq!(
        i.resolve_instance("Prelude.Eq", std::slice::from_ref(&deep_first)),
        missing("Prelude.Eq", &shape)
    );
    assert_eq!(
        i.resolve_instance("Unknown", &[hs_int()]),
        missing("Unknown", &hs_int())
    );

    // I4: a type variable is reported before anything else.
    for ty in [Ty::Gen(0), list(Ty::Gen(0)), list(Ty::Var(3))] {
        assert_eq!(
            i.resolve_instance("Prelude.Eq", std::slice::from_ref(&ty)),
            open("Prelude.Eq", &ty)
        );
        assert_eq!(
            i.resolve_instance("Unknown", std::slice::from_ref(&ty)),
            open("Unknown", &ty)
        );
    }
    let mixed = tuple(vec![color, Ty::Gen(1)]);
    assert_eq!(
        i.resolve_instance("Prelude.Eq", std::slice::from_ref(&mixed)),
        open("Prelude.Eq", &mixed)
    );
}

// -- I5: symbols ---------------------------------------------------------------------

#[test]
fn adr0166_i5_dictionary_symbols_are_defined() {
    let src = "module M (Color(..)) where\n\nimport Data.Map.Strict (Map)\n\n\
               data Color = Red | Green deriving (Eq, Ord, Show)\n";
    // The build with `Main` drops dictionaries; ADR 0240 tests it (adr0240.rs).
    for out in [compile(&[("M.hs", src)])] {
        let defined: BTreeMap<&str, usize> = out
            .core
            .funcs
            .iter()
            .map(|f| (f.name.as_str(), f.params.len()))
            .collect();
        assert!(!out.interface.instances.is_empty());
        for inst in &out.interface.instances {
            assert_eq!(
                defined.get(inst.core_symbol.as_str()),
                Some(&inst.context.len()),
                "{} {:?}",
                inst.class,
                inst.heads
            );
        }
        // Instances are visible whatever the export list says.
        let modules: BTreeSet<&str> = out
            .interface
            .instances
            .iter()
            .map(|i| i.module.as_str())
            .collect();
        for m in ["Prelude", "Data.Map.Internal", "M"] {
            assert!(modules.contains(m), "no instance of {m}");
        }

        fn check(d: &HaskellDict, defined: &BTreeMap<&str, usize>) {
            assert_eq!(defined.get(d.core_symbol.as_str()), Some(&d.args.len()));
            d.args.iter().for_each(|a| check(a, defined));
        }
        let ty = list(tuple(vec![tcon("M.Color"), hs_int()]));
        for class in ["Prelude.Eq", "Prelude.Ord", "Prelude.Show"] {
            check(
                &out.interface
                    .resolve_instance(class, std::slice::from_ref(&ty))
                    .unwrap(),
                &defined,
            );
        }
    }
}

// -- I7: termination -----------------------------------------------------------------

#[test]
fn adr0166_i7_resolution_terminates() {
    let i = compile(&[(
        "M.hs",
        r#"module M (T(..)) where

data T a = T a

class Grow a where
  grow :: a -> Int

instance Grow [[a]] => Grow [a] where
  grow _ = 0

class Loop a where
  loop :: a -> Int

instance Loop (T a) => Loop (T a) where
  loop _ = 0

class Wide a where
  wide :: a -> Int

instance Wide (T (a, a)) => Wide (T a) where
  wide _ = 0

class Twice a where
  twice :: a -> Int

instance Twice Int where
  twice _ = 0

instance (Twice a, Twice a) => Twice [a] where
  twice _ = 0
"#,
    )])
    .interface;
    let nested = |n: usize| (0..n).fold(hs_int(), |t, _| list(t));
    let too_deep = |class: &str, ty: &Ty| Err(HaskellDictError::TooDeep(pred(class, ty.clone())));
    let t_int = tapp(tcon("M.T"), hs_int());

    assert_eq!(
        i.resolve_instance("M.Grow", &[nested(1)]),
        too_deep("M.Grow", &nested(1))
    );
    assert_eq!(
        i.resolve_instance("M.Loop", std::slice::from_ref(&t_int)),
        too_deep("M.Loop", &t_int)
    );
    // The types and the dictionaries double at each step, so the depth alone does not
    // bound the work.
    assert_eq!(
        i.resolve_instance("M.Wide", std::slice::from_ref(&t_int)),
        too_deep("M.Wide", &t_int)
    );
    assert_eq!(
        i.resolve_instance("M.Twice", &[nested(60)]),
        too_deep("M.Twice", &nested(60))
    );
    assert!(i.resolve_instance("M.Twice", &[nested(8)]).is_ok());

    // The depth limit is 64 contexts below the constraint.
    assert!(i.resolve_instance("Prelude.Eq", &[nested(64)]).is_ok());
    assert_eq!(
        i.resolve_instance("Prelude.Eq", &[nested(65)]),
        too_deep("Prelude.Eq", &nested(65))
    );
}
