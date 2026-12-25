-- What Data.Functor.Classes and Numeric read with (ADR 0197).
module GHC.Internal.Read (lex, readParen) where

import Data.Char (isAlpha, isAlphaNum, isDigit, isSpace)

-- The first token and the rest, as GHC's lex.
lex :: ReadS String
lex s = case dropWhile isSpace s of
  [] -> [("", "")]
  t@(c:cs)
    | c `elem` ",;()[]{}`" -> [([c], cs)]
    | isSymbolChar c -> [span isSymbolChar t]
    | c == '"' || c == '\'' -> quoted c [c] cs
    | isAlpha c || c == '_' -> [span (\d -> isAlphaNum d || d == '_' || d == '\'') t]
    | isDigit c ->
        [ (take (length t - length rest) t, rest)
        | ((), rest) <- prim'readUnsigned (const ()) (\_ _ _ _ _ -> ()) t
        ]
    | otherwise -> []
  where
    isSymbolChar d = d `elem` "!@#$%&*+./<=>?\\^|:-~"
    quoted q acc r = case r of
      '\\':d:more -> quoted q (d : '\\' : acc) more
      d:more
        | d == q -> [(reverse (d : acc), more)]
        | otherwise -> quoted q (d : acc) more
      [] -> []

-- The definition of Haskell 2010. The parentheses are optional if the first argument is False.
readParen :: Bool -> ReadS a -> ReadS a
readParen needed g = if needed then mandatory else optional
  where
    optional r = g r ++ mandatory r
    mandatory r = [(x, u) | ("(", s) <- lex r, (x, t) <- optional s, (")", u) <- lex t]
