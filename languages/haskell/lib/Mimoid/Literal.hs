-- String literals of more than 2048 characters (ADR 0219). The lowering keeps their
-- characters in a constant byte string and calls the functions here; no program needs to
-- import this module. A string of more than 2048 characters in this module, or in one that
-- it imports, would make it depend on itself.
module Mimoid.Literal
  ( Lit
  , unpackLit
  , unpackLitWide
  , eqLit
  ) where

-- A constant byte string of the intermediate representation.
data Lit

prim'bytesGet :: Lit -> Int -> Int
prim'bytesLen :: Lit -> Int
prim'seq :: a -> b -> b

-- The characters of a UTF-8 literal.
unpackLit :: Lit -> String
unpackLit s = unpackFrom s (prim'bytesLen s) 0

-- The characters from byte `i` of the `n` bytes. The ones that start in the next 64 bytes are
-- made at once, without a thunk; the rest is delayed.
unpackFrom :: Lit -> Int -> Int -> String
unpackFrom s n i
  | i >= n = []
  | otherwise =
      let end = if n - i <= 64 then n else charStart s (i + 64)
      in prim'seq end (unpackBack s i end (unpackFrom s n end))

-- The start of the character that holds byte `i`.
charStart :: Lit -> Int -> Int
charStart s i = if isTail (prim'bytesGet s i) then charStart s (i - 1) else i

-- Whether a byte of UTF-8 continues a character.
isTail :: Int -> Bool
isTail b = b >= 128 && b < 192

-- The characters between the bytes `from` and `end` in front of `rest`, from the last one.
-- There is at least one.
unpackBack :: Lit -> Int -> Int -> String -> String
unpackBack s from end rest =
  let at = charStart s (end - 1)
  in prim'seq at
       (let c = decodeAt s at
        in prim'seq c (if at <= from then c : rest else unpackBack s from at (c : rest)))

decodeAt :: Lit -> Int -> Char
decodeAt s i
  | b0 < 128 = prim'chr b0
  | b0 < 224 = prim'chr ((b0 - 192) * 64 + tailAt 1)
  | b0 < 240 = prim'chr (((b0 - 224) * 64 + tailAt 1) * 64 + tailAt 2)
  | otherwise = prim'chr ((((b0 - 240) * 64 + tailAt 1) * 64 + tailAt 2) * 64 + tailAt 3)
  where
    b0 = prim'bytesGet s i
    tailAt k = prim'bytesGet s (i + k) - 128

-- The characters of a literal with a surrogate, which UTF-8 cannot hold: each takes three
-- bytes, with seven bits of its number in each, the highest first.
unpackLitWide :: Lit -> String
unpackLitWide s = unpackWideFrom s (prim'bytesLen s) 0

unpackWideFrom :: Lit -> Int -> Int -> String
unpackWideFrom s n i
  | i >= n = []
  | otherwise =
      let end = if n - i <= 63 then n else i + 63
      in prim'seq end (unpackWideBack s i end (unpackWideFrom s n end))

unpackWideBack :: Lit -> Int -> Int -> String -> String
unpackWideBack s from end rest =
  let at = end - 3
      byte k = prim'bytesGet s (at + k)
      c = prim'chr ((byte 0 * 128 + byte 1) * 128 + byte 2)
  in prim'seq c (if at <= from then c : rest else unpackWideBack s from at (c : rest))

-- Whether the matched value has the characters of a literal pattern. It stops at the first
-- difference, as the nested pattern does, and evaluates nothing of the value behind it.
eqLit :: String -> String -> Bool
eqLit [] [] = True
eqLit (x : xs) (y : ys) = if prim'eqChar x y then eqLit xs ys else False
eqLit _ _ = False
