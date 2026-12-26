module Main where

import Control.Exception (ErrorCall (..), evaluate, try)
import Lexer (lexer)
import Parser (Exp (..), parse)

eval :: [(String, Int)] -> Exp -> Int
eval env e = case e of
  Let x a b -> eval ((x, eval env a) : env) b
  Bin '+' a b -> eval env a + eval env b
  Bin '-' a b -> eval env a - eval env b
  Bin '*' a b -> eval env a * eval env b
  Bin _ a b -> eval env a `div` eval env b
  Neg a -> negate (eval env a)
  Lit n -> n
  Var x -> maybe (error ("no variable " ++ x)) id (lookup x env)

main :: IO ()
main = do
  print (lexer "let x1 = 20 in -(x1 / 3) -- a comment")
  let sources =
        [ "1 + 2 * 3 - 4"
        , "let x = 5 in let y = x * x in (y - x) / 2 + -x"
        , "let a' = 2 in\n  a' * (a' + 1)"
        ]
  mapM_ (print . parse . lexer) sources
  mapM_ (print . eval [] . parse . lexer) sources
  print (eval [] (parse (lexer (concat (replicate 200 "1 + ") ++ "1"))))
  r <- try (evaluate (eval [] (parse (lexer "1 + * 2"))))
  putStrLn (either (\(ErrorCall m) -> m) show r)
