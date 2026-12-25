//! Root ADR 0223: lazy patterns, constructor operators and operator definitions of Haskell 2010.
//! The outputs are those of GHC 9.10.3; `fixtures/patterns/ghc.py` writes the ones of the
//! fixtures.

mod ghc_programs;

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_hs::program::compile_program;
use mimoid_lang_common::cli::SourceText;
use mimoid_lang_common::harness::{
    assert_e2e_wasm_and_native, assert_e2e_wasm_and_native_traps, assert_wasip1,
};

fn compile(source: &str) -> Result<Vec<FrontendCoreModule>, String> {
    let mut files: Vec<(String, String)> = vec![("Main.hs".to_owned(), String::new())];
    for line in source.lines() {
        if let Some(name) = line.strip_prefix("@@") {
            files.push((format!("{name}.hs"), String::new()));
        } else if let Some((_, text)) = files.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    let files: Vec<SourceText> = files
        .into_iter()
        .map(|(path, text)| SourceText::utf8(path, text))
        .collect();
    compile_program(&files)
}

fn assert_output(source: &str, expected: &str) {
    let mods = compile(source).unwrap_or_else(|e| panic!("{e} for\n{source}"));
    assert_e2e_wasm_and_native(&mods, expected);
}

/// `value` ends with the exception `message`.
fn assert_exception(decls: &str, value: &str, message: &str) {
    let (pragmas, decls) = decls.rsplit_once("#-}\n").unwrap_or(("", decls));
    let close = if pragmas.is_empty() { "" } else { "#-}\n" };
    assert_output(
        &format!(
            "{pragmas}{close}import Control.Exception\n{decls}\nmain = do\n  \
             r <- try (evaluate ({value}))\n  \
             putStrLn (either (\\e -> displayException (e :: SomeException)) (const \"no exception\") r)\n"
        ),
        &format!("{message}\n"),
    );
}

fn assert_error(source: &str, expected: &str) {
    let err = compile(source).err().unwrap_or_default();
    assert!(
        err.contains(expected),
        "expected {expected:?}, got {err:?} for\n{source}"
    );
}

/// The programs of a fixture that `take` selects, against the results of GHC.
fn assert_fixture(programs: &str, results: &str, take: impl Fn(usize, &str) -> bool) {
    let programs = programs.split("@@").skip(1);
    let mut results = results
        .split_inclusive('\n')
        .fold(Vec::<(&str, &str, String)>::new(), |mut out, line| {
            let head = ["== ", "!! ", "CE "].iter().find(|m| line.starts_with(**m));
            if let Some(mark) = head {
                out.push((mark.trim(), line[3..].trim_end(), String::new()));
            } else if let Some((_, _, text)) = out.last_mut() {
                text.push_str(line);
            }
            out
        })
        .into_iter();
    for (i, program) in programs.enumerate() {
        let (name, source) = program.split_once('\n').expect("a name and a program");
        let (mark, result, expected) = results.next().expect("a result");
        assert_eq!(name, result);
        if !take(i, name) {
            continue;
        }
        eprintln!("{name}");
        match (mark, compile(source)) {
            ("CE", Ok(_)) => panic!("GHC rejects '{name}'"),
            ("CE", Err(_)) => {}
            (_, Err(e)) => panic!("{e} for '{name}'"),
            ("==", Ok(mods)) => {
                assert_e2e_wasm_and_native(&mods, &expected);
                assert_wasip1(&mods, &expected);
            }
            (_, Ok(mods)) => {
                // An exception that nothing catches ends the program without a message.
                assert_e2e_wasm_and_native_traps(&mods, "");
            }
        }
    }
}

const HASKELL2010: (&str, &str) = (
    include_str!("fixtures/patterns/haskell2010.txt"),
    include_str!("fixtures/patterns/haskell2010.out"),
);

/// The white space of `p@ (Just _)` is not checked.
const NOT_YET: &[&str] = &["as tight lazy"];

/// The programs with a lazy pattern or the others, in two halves for the CI shards.
fn assert_haskell2010(lazy: bool, half: usize) {
    let (programs, results) = HASKELL2010;
    assert_fixture(programs, results, |i, name| {
        !NOT_YET.contains(&name) && name.contains("lazy") == lazy && i % 2 == half
    });
}

#[test]
fn adr0223_a1_lazy_programs_match_ghc_1() {
    assert_haskell2010(true, 0);
}

#[test]
fn adr0223_a1_lazy_programs_match_ghc_2() {
    assert_haskell2010(true, 1);
}

#[test]
fn adr0223_a1_other_programs_match_ghc_1() {
    assert_haskell2010(false, 0);
}

#[test]
fn adr0223_a1_other_programs_match_ghc_2() {
    assert_haskell2010(false, 1);
}

fn assert_infix(half: usize) {
    assert_fixture(
        include_str!("fixtures/patterns/infix.txt"),
        include_str!("fixtures/patterns/infix.out"),
        |i, _| i % 2 == half,
    );
}

#[test]
fn adr0223_a4_infix_programs_match_ghc_1() {
    assert_infix(0);
}

#[test]
fn adr0223_a4_infix_programs_match_ghc_2() {
    assert_infix(1);
}

const PLACES: &str = r#"
data R = R { p :: (Int, Int), q :: Int }
class C a where
  m :: a -> (Int, Int) -> Int
  m _ ~(x, y) = 1
instance C Int where
  m n ~(x, y) = n
instance C Bool

argument :: (Int, Int) -> Int
argument ~(a, b) = 1
f1 (x, ~(a, b)) = x
f2 (Just ~(a, b)) = 1
f2 Nothing = 2
f3 [~(a, b), _] = 1
f3 _ = 2
f4 z@(~(a, b)) = 1
f5 R { p = ~(a, b), q = y } = y
f6 x | ~(a, b) <- x = 1
f7 ~x = 1
f8 ~_ = 1
f9 ~(Just x) = 1
f10 ~"ab" = 1
f11 ~3 = 1
f12 ~(!x) = 1
f13 ~(~(a, b)) = 1
f14 ~[a, b] ~(c : d) = 1
~(top1, top2) = undefined :: (Int, Int)
(a, b) `op` ~(c, d) = a + b

inDo :: Maybe Int
inDo = do
  ~(a, b) <- Just undefined
  return 1

main = do
  print (argument undefined, m (2 :: Int) undefined, m True undefined)
  print ((\ ~(a, b) -> 1) undefined, case undefined of { ~(a, b) -> 1 })
  print [f1 (1, undefined), f2 (Just undefined), f3 [undefined, undefined], f4 undefined]
  print [f5 (R undefined 4), f6 undefined, f7 undefined, f8 undefined]
  print [f9 (Nothing :: Maybe Int), f10 undefined, f11 (undefined :: Int), f12 undefined]
  print (f13 undefined, f14 undefined undefined, (1, 2) `op` undefined)
  print (let ~(a, b) = undefined in 1, g undefined, inDo)
  ~(a, b) <- return undefined
  print [1 | ~(a, b) <- [undefined, undefined]]
  where g ~[x] = 5
"#;

const PLACES_OUTPUT: &str =
    "(1,2,1)\n(1,1)\n[1,1,1,1]\n[4,1,1,1]\n[1,1,1,1]\n(1,1,3)\n(1,5,Just 1)\n[1,1]\n";

#[test]
fn adr0223_i1_lazy_patterns_do_not_force() {
    assert_output(PLACES, PLACES_OUTPUT);
    assert_exception(
        "f ~(Just x) = x",
        "f (Nothing :: Maybe Int)",
        "Non-exhaustive patterns in Just x\n",
    );
    assert_exception("f !(~x) = 2", "f undefined", "Prelude.undefined");
}

const STRICT: &str = r#"{-# LANGUAGE Strict, TypeFamilies #-}
import Control.Exception

u :: (Int, Int)
u = undefined
f1, f2, f3 :: (Int, Int) -> Int
f1 ~(a, b) = 1
f2 ~x = 1
f3 ~(~(a, b)) = 1
f4, f5 :: () -> Int
f4 () = let ~(a, b) = u in 1
f5 () = let (a, b) = u in 1
f6 :: (a ~ Int) => a -> Int
f6 ~x = 1

run :: Int -> IO ()
run ~n = do
  ~r <- try (evaluate n) :: IO (Either ErrorCall Int)
  putStrLn (either (\_ -> "stops") show r)

main :: IO ()
main = do
  run (f1 u) >> run (f2 u) >> run (f3 u)
  run (f4 ()) >> run (f5 ())
  run (f6 undefined)
"#;

/// Under `Strict`, the outermost `~` only takes away the `!` that the extension adds, except in
/// `let`.
#[test]
fn adr0223_i1_lazy_patterns_under_strict() {
    assert_output(STRICT, "stops\n1\n1\n1\nstops\n1\n");
}

const ONCE: &str = r#"
import Data.IORef
import System.IO.Unsafe

counted :: IORef Int -> a -> a
counted r x = unsafePerformIO (modifyIORef r (+ 1) >> return x)

f ~(a, b) = a + b
g ~(Just ~(a, b), c) = a + b + c + a

main = do
  r <- newIORef 0
  print (f (counted r (1, 2)))
  readIORef r >>= print
  print (g (counted r (Just (counted r (1, 2)), 3)))
  readIORef r >>= print
"#;

#[test]
fn adr0223_i2_lazy_patterns_force_once() {
    assert_output(ONCE, "3\n1\n7\n3\n");
}

/// Patterns with the variables `x` and `y`, and values that they match and do not match.
const NESTED: &[(&str, &str, &str)] = &[
    ("(x, y)", "(1, 2)", "undefined"),
    ("(Just x, y : _)", "(Just 1, [2])", "(Nothing, [2])"),
    ("[(x, _), (_, y)]", "[(1, 3), (4, 2)]", "[(1, 3)]"),
    (
        "(x : _, Right (Left y))",
        "([1], Right (Left 2))",
        "([], Right (Right ()))",
    ),
    ("(x, z@(Just y))", "(1, Just 2)", "(1, Nothing)"),
    ("(x :+ (y :+ N))", "(1 :+ (2 :+ N))", "(1 :+ N)"),
    (
        "(3, x, 'a', \"b\", y)",
        "(3, 1, 'a', \"b\", 2)",
        "(4, 1, 'a', \"b\", 2)",
    ),
];

#[test]
fn adr0223_i3_lazy_pattern_is_a_let() {
    let mut source = "infixr 5 :+\ndata L = Int :+ L | N\n".to_owned();
    let mut calls = String::new();
    let mut expected = String::new();
    for (i, (pattern, matches, fails)) in NESTED.iter().enumerate() {
        source.push_str(&format!(
            "f{i} ~{0} k = (k, x :: Int, y :: Int)\n\
             g{i} v k = let {pattern} = v in (k, x :: Int, y :: Int)\n\
             u{i} ~{0} = x + y + 1\n",
            if pattern.starts_with(['(', '[']) {
                (*pattern).to_owned()
            } else {
                format!("({pattern})")
            }
        ));
        calls.push_str(&format!(
            "  print (f{i} {matches} 0, g{i} {matches} 0)\n  \
             print (first (f{i} {fails} 7), first (g{i} {fails} 7), u{i} {matches})\n"
        ));
        expected.push_str("((0,1,2),(0,1,2))\n(7,7,4)\n");
    }
    source.push_str("first (k, _, _) = k\nmain = do\n");
    source.push_str(&calls);
    assert_output(&source, &expected);

    // A function that takes its own result.
    assert_output(
        "rep xs = r where { (r, m) = go xs m; go [] ~n = ([], n); \
         go (y : ys) ~n = let (zs, k) = go ys n in (length zs + n : zs, y + k - n) }\n\
         lazy ~(a, b) = (1 : b, 2 : a)\n\
         main = print (let r = lazy r in (take 3 (fst r), take 3 (snd r)))\n",
        "([1,2,1],[2,1,2])\n",
    );

    let magic = "{-# LANGUAGE MagicHash #-}\nimport GHC.Exts\n";
    for decl in ["f ~(I# x) = 1", "f :: Int# -> Int\nf ~x = 1"] {
        assert_error(
            &format!("{magic}{decl}\nmain = print 1\n"),
            "a lazy pattern cannot bind a variable of the unlifted type Int#",
        );
    }
    let unlifted = format!("{magic}f v = let (I# x) = v in 1\ng v = 1 where (I# x, y) = v");
    assert_exception(&unlifted, "f undefined", "Prelude.undefined");
    assert_exception(&unlifted, "g undefined", "Prelude.undefined");
}

const TOKENS: &str = r#"
x ~! y = x + 1
x !~ y = x + 2
(~>) a b = a + b
a <~ b = a - b
a ~~ b = a * b
a!i = a + i
(!!!) a b = a
f {- c -}~(a, b) = 1
g (~(a, b)) [~(c, d)] = 1
h (a,~(b, c)) = a
k
  ~(a, b) = 1
n x !y = x
main = do
  print [1 ~> 2, 5 <~ 2, 3 ~~ 4, 5~!6, 5 !~6]
  print (3!4, 3 ! 4)
  print [f undefined, g undefined [undefined], h (1,undefined), k undefined]
  print (let { x!y = x * y; z !w = w } in (2!3, z 2))
  print (n 1 2, (\ ~(a, b) !c -> c) undefined 3)
"#;

#[test]
fn adr0223_i4_tilde_tokens() {
    assert_output(TOKENS, "[3,3,12,6,7]\n(7,7)\n[1,1,1,1]\n(6,2)\n(1,3)\n");
    assert_exception("n x !y = x", "n 1 undefined", "Prelude.undefined");
    for source in [
        "f ~ (a, b) = 1",
        "f x~(a, b) = x",
        "f (x)~(a, b) = x",
        "f = \\~(a, b) -> 1",
        "f = \\x~(a, b) -> 1",
        "f = \\x!y -> 1",
        "f p@~(a, b) = 1",
        "f p@ ~(a, b) = 1",
        "f x = g ~x",
        "f x = ~x",
    ] {
        assert!(
            compile(&format!("{source}\nmain = print 1\n")).is_err(),
            "{source}"
        );
    }
    assert_error(
        "f x~(a, b) = x\nmain = print 1\n",
        "'~' right after 'x' is an operator",
    );
}

const DEFINITIONS: &str = r#"
infixr 5 `Pair`
infixl 6 :*
infixr 5 :|
infixr 4 +++, +*
data P = E Int | P `Pair` P | P :* P
data N a = a :| [a]
newtype F = F (Int -> Int)

(a `op` b) c = a + b * c
op' a b c = a + b * c
(a <+> b) c d = a + b * c - d
(<->) a b c d = a + b * c - d
((a `deep` b) c) d = a + b * c - d
(plain a) b = a - b
(Just a `mixed` _) c = a + c
mixed Nothing b c = b + c
x : xs +++ ys = x + length xs + length ys
_ +++ ys = length ys
(x : xs +* ys) n = n + x

class K a where
  (<.>) :: a -> a -> Int -> Int
  (_ <.> _) x = x + 1
  dot :: a -> a -> Int -> Int
instance K F where
  (F f <.> F g) x = f (g x)
  (F f `dot` F g) x = g (f x)
instance K Bool where
  (a `dot` b) x = if a then x else 0

pair ((,) a b) = a + b
triple ((,,) a b c) = a + b + c
three (a `Pair` b `Pair` c) = [size a, size b, size c]
three (a `Pair` b :* c) = [size a, size b * size c]
three (a :* b :* c) = [size (a :* b), size c]
three _ = []
size (E n) = n
size (a `Pair` b) = size a - size b
size (a :* b) = size a * size b
mix (a :| b : c) = (a, b, c)
mix (a :| []) = (a, a, [])
neg (-1 : -2 : _) = 1
neg _ = 2
(,) t1 t2 = (3, 4)

main = do
  print [(1 `op` 2) 3, op' 1 2 3, (1 <+> 2) 3 4, (<->) 1 2 3 4, (1 `deep` 2) 3 4, plain 5 3]
  print ((Just 1 `mixed` 5) 2, mixed Nothing 5 2)
  print ([1, 2] +++ [3], [] +++ [3], ([1] +* 'a') 2)
  print ((F (+ 1) <.> F (* 2)) 5, (F (+ 1) `dot` F (* 2)) 5)
  print ((True <.> False) 5, (True `dot` False) 5)
  print (pair (1, 2), triple (1, 2, 3), t1 + t2)
  print [three (E 1 `Pair` E 2 `Pair` E 3), three (E 1 `Pair` E 2 :* E 3), three (E 5 :* E 2 :* E 3)]
  print (mix (1 :| [2, 3]), mix (1 :| []), [neg [-1, -2], neg [1, 2]])
  print (local 1)
  where
    local z = let { (a `add` b) c = a + b + c + z; (a <+> b) c = a * b * c } in ((1 `add` 2) 3, (2 <+> 3) 4)
"#;

const ARROW: &str = "import Control.Arrow
main = print (((+ 1) &&& (* 2)) 5, ((+ 1) *** (* 2)) (1, 2))
";

#[test]
fn adr0223_i5_operator_definitions() {
    assert_output(
        DEFINITIONS,
        "[7,7,3,3,3,2]\n(3,7)\n(3,1,3)\n(11,12)\n(6,5)\n(3,6,7)\n\
         [[1,2,3],[1,6],[10,3]]\n((1,2,[3]),(1,1,[]),[1,2])\n(7,24)\n",
    );
    assert_output(ARROW, "((6,10),(2,4))\n");
    assert_error(
        "f ((,) a) = a\nmain = print 1\n",
        "constructor '(,)' takes 2 arguments, but the pattern gives 1",
    );
}

const INFIX: &str = r#"
import M (I ((:+)), S (..), Rec (..), B (..), Pre (..), sumI)
import qualified M as Q

data D = D { (<+>) :: Int, y :: Int } deriving (Show, Eq)

main = do
  print (1 :+ 2, 1 :+ 2 == (:+) 1 2, (compare (1 :+ 2) (1 :+ 3), first (3 :+ undefined)))
  print (L 1 :- L 2 :- L 3, (L 1 :- L 2) :- L 3, Just (L 1 :- L (-2)))
  print (map (1 :+) [2], map (:+ 1) [2], (zipWith (:+) [1] [2], sumI (1 Q.:+ 2)))
  print ([1 `B` 2, B 1 2], [(1 `B` 2) `Q.C` Just 3], Just (1 `B` 2))
  print ((-1) :& 2, (:&) 1 2, Just (1 :& 2))
  print ([5 :% 6, (5 :% 6) { r2 = 7 }], r1 (5 :% 6), (:%) { r1 = 1, r2 = 2 })
  print ((D 1 2, (<+>) (D 3 4)), (D 1 2) { (<+>) = 5 }, field (D 6 7))
  print [1 :# 2, 1 :@ 2, 1 :? 2]
  print (map names [1 :# 2, 1 :@ 2, 1 :? 2, 1 :% 2])
  print (case 1 :+ 2 of { a :+ b | a > b -> a; a Q.:+ b -> b })
  where
    first (a :+ _) = a
    field D { (<+>) = v } = v
    names (_ :# _) = 'a'
    names (_ :@ _) = 'b'
    names (_ :? _) = 'c'
    names (:%) { r1 = 1 } = 'd'
@@M
module M where

infixr 5 :-
infix 4 `B`
infixl 3 `C`
infixl 7 :+

data I = Int :+ Int deriving (Show, Eq, Ord)
data S = L Int | S :- S deriving (Show, Eq)
data B = Int `B` Int | !B `C` Maybe Int deriving Show
data Pre = (:&) Int Int deriving Show
data Rec
  = (:%) { r1 :: Int, r2 :: Int }
  | Int :# Int
  | {-# UNPACK #-} !Int :@ Int
  | Int :? !Int
  deriving Show

sumI :: I -> Int
sumI (a :+ b) = a + b
"#;

const INFIX_OUTPUT: &str = "\
(1 :+ 2,True,(LT,3))
(L 1 :- (L 2 :- L 3),(L 1 :- L 2) :- L 3,Just (L 1 :- L (-2)))
([1 :+ 2],[2 :+ 1],([1 :+ 2],3))
([1 `B` 2,1 `B` 2],[1 `B` 2 `C` Just 3],Just (1 `B` 2))
((:&) (-1) 2,(:&) 1 2,Just ((:&) 1 2))
([(:%) {r1 = 5, r2 = 6},(:%) {r1 = 5, r2 = 7}],5,(:%) {r1 = 1, r2 = 2})
((D {(<+>) = 1, y = 2},3),D {(<+>) = 5, y = 2},6)
[1 :# 2,1 :@ 2,1 :? 2]
\"abcd\"
2
";

#[test]
fn adr0223_i6_infix_constructors() {
    assert_output(INFIX, INFIX_OUTPUT);
    let strict = "data T = !Int :+ !Int\nf (_ :+ _) = 1";
    assert_exception(strict, "f (undefined :+ 2)", "Prelude.undefined");
    assert_exception(strict, "f ((:+) 1 undefined)", "Prelude.undefined");
}

/// Patterns and `Show` use the fixity of the constructor that the name refers to (ADR 0197).
#[test]
fn adr0223_i6_fixities_are_per_definition() {
    assert_output(
        "\
module Main where
import qualified A
infixl 6 :+
data U = Int :+ Int deriving Show
data V = N Int | V :* V deriving Show
infixl 7 :*
f :: A.T -> Int
f (_ A.:+ _ A.:+ A.L c) = c
f _ = 0
g :: V -> Int
g (_ :* _ :* N c) = c
g _ = 0
g' :: V -> String
g' (x :* y :* _) = show (x, y)
g' _ = []
h :: [U] -> Int
h (a :+ b : _) = a + b
h _ = 0
main :: IO ()
main = do
  print (f (A.L 1 A.:+ (A.L 2 A.:+ A.L 3)), f ((A.L 1 A.:+ A.L 2) A.:+ A.L 3))
  print (g ((N 1 :* N 2) :* N 3), g (N 1 :* (N 2 :* N 3)))
  putStrLn (g' (N 1 :* N 2 :* N 3))
  print (h [1 :+ 2])
  print (Just (1 :+ 2), A.L 1 A.:+ A.L 2)
@@A
module A where
infixr 5 :+
data T = L Int | T :+ T deriving Show
",
        "(3,0)\n(3,0)\n(N 1,N 2)\n3\n(Just (1 :+ 2),L 1 :+ L 2)\n",
    );
}

/// Every place of a pattern takes a record pattern without parentheses.
#[test]
fn adr0223_a1_record_patterns_match_ghc() {
    ghc_programs::check(include_str!("adr0223/records.txt"), "");
}
