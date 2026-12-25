//! The alternatives of a bind and of a `let`, the `do` of the monads other than `IO`, and the
//! patterns that do not cover every value. The expected texts are those of Idris 2 0.8.0; for a
//! pattern that covers too little, only the place and the wording of the error are of mimoid.

use mimoid::frontend_ir::FrontendCoreModule;
use mimoid_idris2::lower::FRONTEND;
use mimoid_lang_common::cli::compile_program;
use mimoid_lang_common::harness::{assert_e2e_stops_after, assert_e2e_wasm_and_native};
use std::path::Path;

fn compile(src: &str) -> Vec<FrontendCoreModule> {
    compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]).expect("compile")
}

fn assert_prints(src: &str, expected: &str) {
    assert_e2e_wasm_and_native(&compile(src), expected);
}

#[track_caller]
fn assert_error(src: &str, expected: &str) {
    match compile_program(&FRONTEND, &[(Path::new("Main.idr"), src)]) {
        Ok(_) => panic!("compiled"),
        Err(e) => assert!(e.contains(expected), "{e}"),
    }
}

#[test]
fn an_alternative_of_a_bind_in_io_gives_the_whole_do() {
    assert_prints(
        r#"module Main

get : Int -> IO (Maybe Int)
get 0 = pure Nothing
get n = pure (Just n)

run : Int -> IO Int
run k = do
  Just x <- get k
    | Nothing => do putStrLn "none"
                    pure 100
  putStrLn "some"
  pure (x + 1)

main : IO ()
main = do
  a <- run 0
  printLn a
  b <- run 5
  printLn b
  Just 1 <- get 2
    | Just y => putStrLn ("just " ++ show y)
    | Nothing => putStrLn "nothing"
  putStrLn "unreached"
"#,
        "none\n100\nsome\n6\njust 2\n",
    );
}

#[test]
fn an_alternative_of_a_let_gives_the_whole_let() {
    assert_prints(
        r#"module Main

f : Maybe Int -> Int
f m = let Just x = m
            | Nothing => 7
          y = x * 2
      in y + 1

g : Either String Int -> String
g e = let Right n = e
            | Left msg => "L " ++ msg
      in "R " ++ show n

main : IO ()
main = do
  printLn (f Nothing)
  printLn (f (Just 4))
  putStrLn (g (Left "bad"))
  putStrLn (g (Right 3))
  let (Just z) = the (Maybe Int) Nothing
    | Nothing => putStrLn "let none"
  printLn z
"#,
        "7\n9\nL bad\nR 3\nlet none\n",
    );
}

#[test]
fn a_do_in_maybe_uses_the_bind_of_maybe() {
    assert_prints(
        r#"module Main

safeDiv : Int -> Int -> Maybe Int
safeDiv _ 0 = Nothing
safeDiv a b = Just (a `div` b)

calc : Int -> Int -> Maybe Int
calc a b = do
  x <- safeDiv a b
  y <- safeDiv x 2
  pure (x + y)

alt : Maybe (Maybe Int) -> Maybe Int
alt m = do
  Just x <- m
    | Nothing => Just 42
  pure (x + 1)

main : IO ()
main = do
  printLn (calc 20 2)
  printLn (calc 20 0)
  printLn (alt Nothing)
  printLn (alt (Just Nothing))
  printLn (alt (Just (Just 1)))
"#,
        "Just 15\nNothing\nNothing\nJust 42\nJust 2\n",
    );
}

#[test]
fn a_do_in_either_and_list_uses_their_bind() {
    assert_prints(
        r#"module Main

p : Int -> Either String Int
p 0 = Left "zero"
p n = Right n

q : Int -> Int -> Either String Int
q a b = do
  x <- p a
  let y = x + 1
  z <- p b
  Right (y * z)

r : List (Int, Maybe Char) -> List Char
r xs = do
  (n, Just c) <- xs
    | (_, Nothing) => ['-', '-']
  [c]

main : IO ()
main = do
  printLn (q 1 2)
  printLn (q 0 2)
  printLn (q 3 0)
  printLn (r [(1, Just 'a'), (2, Nothing), (3, Just 'b')])
  printLn (do { x <- [1, 2, 3]; y <- [10, 20]; pure (the Int (x + y)) })
"#,
        "Right 4\nLeft \"zero\"\nLeft \"zero\"\n['a', '-', '-', 'b']\n[11, 21, 12, 22, 13, 23]\n",
    );
}

#[test]
fn a_do_uses_a_declared_monad() {
    assert_prints(
        r#"module Main

record St (a : Type) where
  constructor MkSt
  runSt : Int -> (a, Int)

Functor St where
  map f (MkSt g) = MkSt (\s => let (a, s2) = g s in (f a, s2))

Applicative St where
  pure x = MkSt (\s => (x, s))
  (MkSt f) <*> (MkSt g) = MkSt (\s => let (h, s2) = f s in let (a, s3) = g s2 in (h a, s3))

Monad St where
  (MkSt g) >>= f = MkSt (\s => let (a, s2) = g s in runSt (f a) s2)

tick : St Int
tick = MkSt (\s => (s, s + 1))

two : St (Int, Int)
two = do
  a <- tick
  _ <- tick
  b <- tick
  pure (a, b)

look : St (Maybe Int)
look = MkSt (\s => (if s > 5 then Just s else Nothing, s + 100))

alt : St Int
alt = do
  Just n <- look
    | Nothing => pure (-1)
  tick

main : IO ()
main = do
  printLn (runSt two 10)
  printLn (runSt alt 1)
  printLn (runSt alt 9)
"#,
        "((10, 12), 13)\n(-1, 101)\n(109, 110)\n",
    );
}

#[test]
fn a_do_uses_a_given_monad() {
    assert_prints(
        r#"module Main

twice : Monad m => m Int -> m Int
twice act = do
  x <- act
  y <- act
  pure (x + y)

pick : Monad m => m (Maybe Int) -> m Int
pick act = do
  Just x <- act
    | Nothing => pure 0
  pure (x + 1)

main : IO ()
main = do
  printLn (twice (Just 3))
  printLn (twice [1, 2])
  printLn (pick (Just (Just 8)))
  printLn (pick (the (Maybe (Maybe Int)) (pure Nothing)))
"#,
        "Just 6\n[2, 3, 3, 4]\nJust 9\nJust 0\n",
    );
}

#[test]
fn the_methods_of_the_built_in_monads() {
    assert_prints(
        r#"module Main

inc : Functor f => f Int -> f Int
inc = map (+ 1)

join2 : Monad m => m (m Int) -> m Int
join2 x = x >>= (\y => y)

main : IO ()
main = do
  printLn (inc (Just 3))
  printLn (inc [1, 2])
  printLn (join2 [[1, 2], [3]])
  printLn (Just 4 >>= (\x => if x > 3 then Nothing else Just (x + 1)))
  printLn (the (Either String Int) (Right 2 >>= (\x => Left (show (the Int x)))))
  printLn (the (Maybe Int) (Just (+ 1) <*> Just 5))
  n <- map (+ 1) (pure 6)
  printLn (the Int n)
"#,
        "Just 4\n[2, 3]\n[1, 2, 3]\nNothing\nLeft \"2\"\nJust 6\n7\n",
    );
}

#[test]
fn patterns_that_cover_every_value_need_no_alternative() {
    assert_prints(
        r#"module Main

f : (Int, Int) -> Int
f p = let (a, b) = p in a + b

main : IO ()
main = do
  (x, y) <- pure (1, the Int 2)
  let (z, w) = (the Int 3, the Int 4)
  printLn (x + y + z + w + f (5, 6))
  () <- putStrLn "u"
  [a, b] <- pure (the (List Int) [1, 2, 3])
    | [] => putStrLn "empty"
    | xs => printLn xs
  printLn (a + b)
"#,
        "21\nu\n[1, 2, 3]\n",
    );
}

#[test]
fn a_bind_that_covers_too_little_is_an_error() {
    assert_error(
        r#"module Main

main : IO ()
main = do
  Just x <- pure (Just 1)
  printLn (the Int x)
"#,
        "5:3: the pattern does not cover every value",
    );
}

#[test]
fn a_let_that_covers_too_little_is_an_error() {
    assert_error(
        r#"module Main

f : Maybe Int -> Int
f m = let Just x = m in x

main : IO ()
main = printLn (f (Just 1))
"#,
        "4:11: the pattern does not cover every value",
    );
}

#[test]
fn alternatives_that_cover_too_little_are_an_error() {
    assert_error(
        r#"module Main

f : Maybe Int -> Int
f m = let Just x = m
            | Just 3 => 2
      in x

main : IO ()
main = printLn (f (Just 1))
"#,
        "4:11: the pattern does not cover every value",
    );
}

#[test]
fn a_lambda_that_covers_too_little_is_an_error() {
    assert_error(
        r#"module Main

f : Maybe Int -> Int
f = \(Just x) => x

main : IO ()
main = printLn (f (Just 1))
"#,
        "4:6: the pattern does not cover every value",
    );
}

#[test]
fn a_do_without_a_monad_is_an_error() {
    assert_error(
        r#"module Main

data Box a = MkBox a

f : Box Int -> Box Int
f b = do
  x <- b
  MkBox (x + 1)

main : IO ()
main = putStrLn "x"
"#,
        "6:7: cannot determine the monad of this `do`",
    );
}

#[test]
fn the_monad_of_io_is_not_passed_to_a_function() {
    assert_error(
        r#"module Main

twice : Monad m => m Int -> m Int
twice act = do
  x <- act
  y <- act
  pure (x + y)

pick : Monad m => m (Maybe Int) -> m Int
pick act = do
  Just x <- act
    | Nothing => pure 0
  pure (x + 1)

main : IO ()
main = do
  n <- twice (do putStrLn "act"; pure 4)
  printLn n
  printLn (twice (Just 3))
  printLn (twice [1, 2])
  printLn (pick (Just (Just 8)))
  k <- pick (pure Nothing)
  printLn k
"#,
        "the `Monad` of `IO` cannot be passed to `twice`",
    );
}

#[test]
fn a_partial_function_stops_at_a_pattern_that_does_not_match() {
    assert_e2e_stops_after(
        &compile(
            r#"module Main

partial
f : Maybe Int -> IO Int
f m = do
  Just x <- pure m
  pure x

partial
main : IO ()
main = do
  a <- f (Just 1)
  printLn a
  b <- f Nothing
  printLn b
"#,
        ),
        "1\n",
    );
}

#[test]
fn the_io_of_has_io_runs_its_actions_in_order() {
    assert_prints(
        r#"module Main

greet : HasIO io => Maybe String -> io ()
greet m = do
  Just name <- pure m
    | Nothing => putStrLn "nobody"
  putStrLn "hello"
  putStrLn name

main : IO ()
main = do
  greet (Just "you")
  greet Nothing
"#,
        "hello\nyou\nnobody\n",
    );
}

#[test]
fn a_function_of_a_namespace_does_not_hide_a_method() {
    assert_prints(
        r#"module Main

data Box a = MkBox a

namespace Inner
  export
  pure : a -> Box a
  pure x = MkBox x

unbox : Box a -> a
unbox (MkBox x) = x

later : IO () -> IO ()
later act = act

main : IO ()
main = do
  x <- pure (unbox (the (Box Int) (pure 5)))
  printLn x
  later (do printLn (unbox (pure 6))
            pure ())
  y <- the (IO Int) (pure 7)
  printLn y
"#,
        "5\n6\n7\n",
    );
}
