{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
-- The Prelude of mimoid-hs (ADR 0049).
--
-- A type signature without a binding declares a reserved builtin: its name starts with
-- prim', and the lowering implements it with operations of the intermediate
-- representation. Everything else is defined here in Haskell.
module Prelude where

import qualified GHC.Prim

infixr 9 .
infixl 9 !!
infixr 8 ^, **
infixl 7 *, /, `quot`, `rem`, `div`, `mod`
infixl 6 +, -
infixr 6 <>
infixr 5 :, ++
infix 4 ==, /=, <, <=, >=, >, `elem`, `notElem`
infixl 4 <$>, <$, <*>, *>, <*
infixr 3 &&
infixr 2 ||
infixl 1 >>, >>=
infixr 1 =<<
infixr 0 $, $!, `seq`

data Bool = False | True
data Maybe a = Nothing | Just a
data Either a b = Left a | Right b
data Ordering = LT | EQ | GT
data Int
-- An exact integer: an immediate when it fits in 63 bits, and a heap value otherwise
-- (ADR 0175).
data Integer
-- The decimal digits of an integer as bytes, after a '-' for a negative one (ADR 0185).
data Decimal
data Word
data Double
data Float
data Char
newtype IO a = IO (GHC.Prim.State# GHC.Prim.RealWorld -> (# GHC.Prim.State# GHC.Prim.RealWorld, a #))

type Rational = Double
type String = [Char]
type ShowS = String -> String
type FilePath = String

-- Reserved builtins ----------------------------------------------------------

prim'addInt, prim'subInt, prim'mulInt :: Int -> Int -> Int
-- A division throws when the divisor is 0 and when the quotient does not fit.
prim'quotInt, prim'remInt, prim'divInt, prim'modInt :: Int -> Int -> Int
prim'andInt, prim'orInt, prim'xorInt, prim'shiftLInt, prim'lshrWord :: Int -> Int -> Int
prim'negInt :: Int -> Int
prim'eqInt, prim'neInt, prim'ltInt, prim'leInt, prim'gtInt, prim'geInt :: Int -> Int -> Bool
prim'addInteger, prim'subInteger, prim'mulInteger :: Integer -> Integer -> Integer
prim'negInteger :: Integer -> Integer
prim'eqInteger, prim'ltInteger, prim'leInteger :: Integer -> Integer -> Bool
-- Whether the integer is an immediate, and the value of an immediate.
prim'integerIsSmall :: Integer -> Bool
prim'integerSmallVal :: Integer -> Int
prim'intToInteger :: Int -> Integer
-- The division truncated toward zero, by a divisor other than 0, and x * 2^n and the floor of
-- x / 2^n for n >= 0 (ADR 0185).
prim'quotInteger, prim'remInteger :: Integer -> Integer -> Integer
prim'shiftLInteger, prim'shiftRInteger :: Integer -> Int -> Integer
-- The number of bits of the magnitude.
prim'integerBits :: Integer -> Int
prim'integerToDecimal :: Integer -> Decimal
prim'decimalLen :: Decimal -> Int
prim'decimalByte :: Decimal -> Int -> Int
prim'narrowWord :: Int -> Word
prim'wordToInt :: Word -> Int
prim'addWord, prim'subWord, prim'mulWord :: Word -> Word -> Word
prim'quotWord, prim'remWord, prim'divWord, prim'modWord :: Word -> Word -> Word
prim'negWord :: Word -> Word
prim'eqWord, prim'neWord, prim'ltWord, prim'leWord, prim'gtWord, prim'geWord :: Word -> Word -> Bool
prim'addDouble, prim'subDouble, prim'mulDouble, prim'divDouble :: Double -> Double -> Double
prim'negDouble, prim'absDouble, prim'sqrtDouble :: Double -> Double
prim'eqDouble, prim'neDouble, prim'ltDouble, prim'leDouble, prim'gtDouble, prim'geDouble :: Double -> Double -> Bool
prim'intToDouble :: Int -> Double
prim'truncDouble :: Double -> Int
prim'doubleToFloat :: Double -> Float
prim'floatToDouble :: Float -> Double
prim'eqChar, prim'neChar, prim'ltChar, prim'leChar, prim'gtChar, prim'geChar :: Char -> Char -> Bool
prim'ord :: Char -> Int
prim'chr :: Int -> Char
prim'ioPure :: a -> IO a
prim'ioBind :: IO a -> (a -> IO b) -> IO b
prim'ioThen :: IO a -> IO b -> IO b
prim'putStr :: String -> IO ()
prim'error :: String -> a
prim'seq :: a -> b -> b
prim'unsafeCoerce :: a -> b

-- Basic functions --------------------------------------------------------------

-- `show` of an Int, digit by digit; the digits of a negative number are taken from the
-- negative value, so that minBound shows correctly.
prim'showInt :: Int -> String
prim'showInt n = if n < 0 then '-' : showNegDigits n "" else showNegDigits (negate n) ""

showNegDigits :: Int -> String -> String
showNegDigits n acc =
  let q = prim'quotInt n 10
      c = prim'chr (48 - prim'remInt n 10)
  in if q == 0 then c : acc else showNegDigits q (c : acc)

-- `show` of the 64 bits as an unsigned number.
prim'showWordBits :: Int -> String
prim'showWordBits n =
  if n >= 0
    then prim'showInt n
    else
      let w = prim'narrowWord n
          q = prim'wordToInt (prim'quotWord w 10)
          r = prim'wordToInt (prim'remWord w 10)
      in showNegDigits (negate q) [prim'chr (48 + r)]

-- The order of the unsigned numbers is that of the Ints with the top bit changed.
prim'flipTopBit :: Int -> Int
prim'flipTopBit n = prim'xorInt n minBound

prim'divZeroError, prim'overflowError :: a
prim'divZeroError = prim'error "divide by zero"
prim'overflowError = prim'error "arithmetic overflow"

prim'succError, prim'predError :: String -> a
prim'succError ty =
  prim'error ("Enum.succ{" ++ ty ++ "}: tried to take `succ' of last tag in enumeration")
prim'predError ty =
  prim'error ("Enum.pred{" ++ ty ++ "}: tried to take `pred' of first tag in enumeration")

prim'toEnumError :: String -> Int -> String -> a
prim'toEnumError ty n range =
  prim'error
    ( "Enum.toEnum{" ++ ty ++ "}: tag (" ++ prim'showInt n
        ++ ") is outside of enumeration's range " ++ range
    )

prim'fromEnumError :: String -> String -> a
prim'fromEnumError ty value =
  prim'error
    ( "Enum.fromEnum{" ++ ty ++ "}: value (" ++ value
        ++ ") is outside of Int's bounds (-9223372036854775808,9223372036854775807)"
    )

putStr :: String -> IO ()
putStr s = prim'putStr s

putStrLn :: String -> IO ()
putStrLn s = prim'putStr (s ++ "\n")

(.) :: (b -> c) -> (a -> b) -> a -> c
(.) f g = \x -> f (g x)

($) :: (a -> b) -> a -> b
($) f x = f x

(++) :: [a] -> [a] -> [a]
(++) [] ys = ys
(++) (x:xs) ys = x : (xs ++ ys)

(!!) :: [a] -> Int -> a
(!!) xs n = if n < 0 then error "Prelude.!!: negative index" else listIndex xs n

listIndex :: [a] -> Int -> a
listIndex (x:xs) n = if n == 0 then x else listIndex xs (n - 1)
listIndex [] _ = error "Prelude.!!: index too large"

(&&), (||) :: Bool -> Bool -> Bool
(&&) True x = x
(&&) False _ = False
(||) True _ = True
(||) False x = x

not :: Bool -> Bool
not True = False
not False = True

otherwise :: Bool
otherwise = True

fst :: (a, b) -> a
fst (a, _) = a

snd :: (a, b) -> b
snd (_, b) = b

id :: a -> a
id x = x

const :: a -> b -> a
const x _ = x

map :: (a -> b) -> [a] -> [b]
map _ [] = []
map f (x:xs) = f x : map f xs

filter :: (a -> Bool) -> [a] -> [a]
filter _ [] = []
filter p (x:xs) = if p x then x : filter p xs else filter p xs

listFoldr :: (a -> b -> b) -> b -> [a] -> b
listFoldr _ z [] = z
listFoldr f z (x:xs) = f x (listFoldr f z xs)

listFoldl :: (b -> a -> b) -> b -> [a] -> b
listFoldl _ z [] = z
listFoldl f z (x:xs) = listFoldl f (f z x) xs

listFoldl' :: (b -> a -> b) -> b -> [a] -> b
listFoldl' _ z [] = z
listFoldl' f z (x:xs) = let z' = f z x in prim'seq z' (listFoldl' f z' xs)

scanl :: (b -> a -> b) -> b -> [a] -> [b]
scanl f q ls = q : (case ls of
  [] -> []
  x:xs -> scanl f (f q x) xs)

scanl1 :: (a -> a -> a) -> [a] -> [a]
scanl1 f (x:xs) = scanl f x xs
scanl1 _ [] = []

scanr :: (a -> b -> b) -> b -> [a] -> [b]
scanr _ q0 [] = [q0]
scanr f q0 (x:xs) = case scanr f q0 xs of
  qs@(q:_) -> f x q : qs
  [] -> []

scanr1 :: (a -> a -> a) -> [a] -> [a]
scanr1 _ [] = []
scanr1 _ [x] = [x]
scanr1 f (x:xs) = case scanr1 f xs of
  qs@(q:_) -> f x q : qs
  [] -> []

listLength :: [a] -> Int
listLength xs = lengthFrom 0 xs

lengthFrom :: Int -> [a] -> Int
lengthFrom n [] = n
lengthFrom n (_:xs) = let n' = n + 1 in prim'seq n' (lengthFrom n' xs)

head :: [a] -> a
head (x:_) = x
head [] = error "Prelude.head: empty list"

tail :: [a] -> [a]
tail (_:xs) = xs
tail [] = error "Prelude.tail: empty list"

listNull :: [a] -> Bool
listNull [] = True
listNull _ = False

reverse :: [a] -> [a]
reverse l = reverseOnto l []

reverseOnto :: [a] -> [a] -> [a]
reverseOnto [] acc = acc
reverseOnto (x:xs) acc = reverseOnto xs (x : acc)

take :: Int -> [a] -> [a]
take n xs = if n <= 0 then [] else case xs of
  [] -> []
  (y:ys) -> y : take (n - 1) ys

drop :: Int -> [a] -> [a]
drop n xs = if n <= 0 then xs else case xs of
  [] -> []
  (_:ys) -> drop (n - 1) ys

zip :: [a] -> [b] -> [(a, b)]
zip (a:as) (b:bs) = (a, b) : zip as bs
zip _ _ = []

zipWith :: (a -> b -> c) -> [a] -> [b] -> [c]
zipWith f (a:as) (b:bs) = f a b : zipWith f as bs
zipWith _ _ _ = []

repeat :: a -> [a]
repeat x = x : repeat x

cycle :: [a] -> [a]
cycle [] = error "Prelude.cycle: empty list"
cycle xs = let ys = xs ++ ys in ys

iterate :: (a -> a) -> a -> [a]
iterate f x = x : iterate f (f x)

-- Rounds to the nearest integer, and to the even one at a half, as GHC's round.
round :: (Real a, Integral b) => a -> b
round x = fromInteger (roundToInteger (toRational x))

-- An infinity and a NaN give the integers that GHC gives, whose low 64 bits are 0.
roundToInteger :: Double -> Integer
roundToInteger !x
  | x > (-4.611686018427387904e18) && x < 4.611686018427387904e18 =
      prim'intToInteger (prim'roundDouble x)
  | x - x == 0.0 = wholeToInteger x 0
  | x > 0.0 = 2 ^ (1024 :: Int)
  | x < 0.0 = negate (2 ^ (1024 :: Int))
  | otherwise = 3 * 2 ^ (1023 :: Int)

-- x * 2^e, where x is a whole number of at least 2^61. Halving it down to 2^61 is exact.
wholeToInteger :: Double -> Int -> Integer
wholeToInteger !x !e
  | x > (-4.611686018427387904e18) && x < 4.611686018427387904e18 =
      prim'intToInteger (prim'truncDouble x) * 2 ^ e
  | otherwise = wholeToInteger (x / 2.0) (e + 1)

prim'roundDouble :: Double -> Int
prim'roundDouble x =
  let n = prim'truncDouble x
      r = x - prim'intToDouble n
      half = if x < 0.0 then 0.0 - r else r
      away = if x < 0.0 then n - 1 else n + 1
  in if half > 0.5 then away
     else if half < 0.5 then n
     else if even n then n else away

-- Classes ----------------------------------------------------------------------

class Eq a where
  (==), (/=) :: a -> a -> Bool
  x /= y = not (x == y)
  x == y = not (x /= y)

class Eq a => Ord a where
  compare :: a -> a -> Ordering
  (<), (<=), (>), (>=) :: a -> a -> Bool
  max, min :: a -> a -> a
  compare x y = if x == y then EQ else if x <= y then LT else GT
  x < y = case compare x y of { LT -> True; _ -> False }
  x <= y = case compare x y of { GT -> False; _ -> True }
  x > y = case compare x y of { GT -> True; _ -> False }
  x >= y = case compare x y of { LT -> False; _ -> True }
  max x y = if x <= y then y else x
  min x y = if x <= y then x else y

class Show a where
  showsPrec :: Int -> a -> ShowS
  show :: a -> String
  showList :: [a] -> ShowS
  showsPrec _ x s = show x ++ s
  show x = showsPrec 0 x ""
  showList ls s = showListWith shows ls s

class Num a where
  (+), (-), (*) :: a -> a -> a
  negate, abs, signum :: a -> a
  fromInteger :: Integer -> a
  x - y = x + negate y
  negate x = fromInteger 0 - x

class Num a => Fractional a where
  (/) :: a -> a -> a
  fromRational :: Rational -> a

class (Num a, Ord a) => Integral a where
  quot, rem, div, mod :: a -> a -> a
  quotRem, divMod :: a -> a -> (a, a)
  toInteger :: a -> Integer
  quotRem x y = (quot x y, rem x y)
  divMod x y = (div x y, mod x y)

class (Num a, Ord a) => Real a where
  toRational :: a -> Rational

class Fractional a => Floating a where
  pi :: a
  exp, log, sqrt :: a -> a
  (**), logBase :: a -> a -> a
  sin, cos, tan :: a -> a
  asin, acos, atan :: a -> a
  sinh, cosh, tanh :: a -> a
  asinh, acosh, atanh :: a -> a
  x ** y = exp (log x * y)
  logBase x y = log y / log x
  sqrt x = x ** 0.5
  tan x = sin x / cos x
  sinh x = (exp x - exp (negate x)) / 2.0
  cosh x = (exp x + exp (negate x)) / 2.0
  tanh x = sinh x / cosh x
  asinh x = log (x + sqrt (x * x + 1.0))
  acosh x = log (x + sqrt (x * x - 1.0))
  atanh x = 0.5 * log ((1.0 + x) / (1.0 - x))

class (Real a, Floating a) => RealFloat a where
  isNaN, isInfinite, isNegativeZero :: a -> Bool

class Enum a where
  succ, pred :: a -> a
  toEnum :: Int -> a
  fromEnum :: a -> Int
  enumFrom :: a -> [a]
  enumFromThen, enumFromTo :: a -> a -> [a]
  enumFromThenTo :: a -> a -> a -> [a]
  succ x = toEnum (fromEnum x + 1)
  pred x = toEnum (fromEnum x - 1)
  enumFrom x = map toEnum (enumFromInt (fromEnum x))
  enumFromTo x y = map toEnum (enumFromToInt (fromEnum x) (fromEnum y))
  enumFromThen x y = map toEnum (enumFromThenInt (fromEnum x) (fromEnum y))
  enumFromThenTo x y z = map toEnum (enumFromThenToInt (fromEnum x) (fromEnum y) (fromEnum z))

class Bounded a where
  minBound, maxBound :: a

class Read a where
  readsPrec :: Int -> String -> [(a, String)]
  readList :: String -> [([a], String)]
  readList s = readListDefault reads s

reads :: Read a => String -> [(a, String)]
reads = readsPrec 0

read :: Read a => String -> a
read s = case [x | (x, rest) <- reads s, all isSpaceChar rest] of
  (x:_) -> x
  [] -> error "Prelude.read: no parse"

readListDefault :: (String -> [(a, String)]) -> String -> [([a], String)]
readListDefault r s = case dropWhile isSpaceChar s of
  ('[':rest) -> readElems r (dropWhile isSpaceChar rest)
  _ -> []
  where
    readElems _ (']':rs) = [([], rs)]
    readElems rd str =
      [ (x : xs, rs2)
      | (x, rs1) <- rd str
      , let rs1' = dropWhile isSpaceChar rs1
      , (xs, rs2) <- case rs1' of
          (',':more) -> readElems rd (dropWhile isSpaceChar more)
          (']':more) -> [([], more)]
          _ -> []
      ]

class Functor f where
  fmap :: (a -> b) -> f a -> f b
  (<$) :: a -> f b -> f a
  x <$ fb = fmap (const x) fb

class Functor f => Applicative f where
  pure :: a -> f a
  (<*>) :: f (a -> b) -> f a -> f b
  (*>) :: f a -> f b -> f b
  (<*) :: f a -> f b -> f a
  a *> b = fmap (const id) a <*> b
  a <* b = fmap const a <*> b

class Applicative m => Monad m where
  (>>=) :: m a -> (a -> m b) -> m b
  (>>) :: m a -> m b -> m b
  return :: a -> m a
  m >> k = m >>= \_ -> k
  return = pure

class Monad m => MonadFail m where
  fail :: String -> m a

class Semigroup a where
  (<>) :: a -> a -> a

class Semigroup a => Monoid a where
  mempty :: a
  mappend :: a -> a -> a
  mconcat :: [a] -> a
  mappend = (<>)
  mconcat xs = listFoldr mappend mempty xs

class Foldable t where
  fold :: Monoid m => t m -> m
  foldMap :: Monoid m => (a -> m) -> t a -> m
  foldr :: (a -> b -> b) -> b -> t a -> b
  foldl :: (b -> a -> b) -> b -> t a -> b
  foldl' :: (b -> a -> b) -> b -> t a -> b
  foldr1 :: (a -> a -> a) -> t a -> a
  foldl1 :: (a -> a -> a) -> t a -> a
  toList :: t a -> [a]
  null :: t a -> Bool
  length :: t a -> Int
  elem :: Eq a => a -> t a -> Bool
  maximum :: Ord a => t a -> a
  minimum :: Ord a => t a -> a
  sum :: Num a => t a -> a
  product :: Num a => t a -> a

  fold = foldMap id
  foldMap f = foldr (mappend . f) mempty
  foldr f z t = listFoldr f z (foldMap (\x -> [x]) t)
  foldl f z t = listFoldl f z (foldMap (\x -> [x]) t)
  foldl' f z0 xs = foldr (\x k z -> let z' = f z x in prim'seq z' (k z')) id xs z0
  foldr1 f t = listFoldr1 "foldr1: empty structure" f (toList t)
  foldl1 f t = listFoldl1 "foldl1: empty structure" f (toList t)
  toList = foldr (:) []
  null = foldr (\_ _ -> False) True
  length = foldl' (\c _ -> c + 1) 0
  elem x t = listElem x (toList t)
  maximum xs = listMaximum (toList xs)
  minimum xs = listMinimum (toList xs)
  sum = foldl' (+) 0
  product = foldl' (*) 1

class (Functor t, Foldable t) => Traversable t where
  traverse :: Applicative f => (a -> f b) -> t a -> f (t b)
  sequenceA :: Applicative f => t (f a) -> f (t a)
  mapM :: Monad m => (a -> m b) -> t a -> m (t b)
  sequence :: Monad m => t (m a) -> m (t a)

  traverse f = sequenceA . fmap f
  sequenceA = traverse id
  mapM = traverse
  sequence = sequenceA

-- Instances of the builtin types -------------------------------------------------

instance Eq Int where
  (==) = prim'eqInt
  (/=) = prim'neInt

instance Ord Int where
  (<) = prim'ltInt
  (<=) = prim'leInt
  (>) = prim'gtInt
  (>=) = prim'geInt
  compare x y = if prim'ltInt x y then LT else if prim'eqInt x y then EQ else GT

instance Num Int where
  (+) = prim'addInt
  (-) = prim'subInt
  (*) = prim'mulInt
  negate = prim'negInt
  abs n = if n < 0 then prim'negInt n else n
  signum n = if n < 0 then -1 else if n == 0 then 0 else 1
  fromInteger = prim'integerToIntWrap

instance Integral Int where
  quot = prim'quotInt
  rem = prim'remInt
  div = prim'divInt
  mod = prim'modInt
  quotRem a b = if b == 0 then prim'divZeroError else (prim'quotInt a b, prim'remInt a b)
  divMod a b = if b == 0 then prim'divZeroError else (prim'divInt a b, prim'modInt a b)
  toInteger = prim'intToInteger

instance Real Int where
  toRational = prim'intToDouble

instance Bounded Int where
  minBound = (-9223372036854775807) - 1
  maxBound = 9223372036854775807

instance Read Int where
  readsPrec _ s = prim'readInt s

-- The integer at the start of the string, modulo 2^64, and the rest.
prim'readInt :: String -> [(Int, String)]
prim'readInt s =
  [ (if neg then negate n else n, rest)
  | (WrittenInt neg radix ds, rest) <- readWritten s
  , let n = digitsToInt radix ds
  ]

prim'readInteger :: String -> [(Integer, String)]
prim'readInteger s =
  [ (if neg then negate n else n, rest)
  | (WrittenInt neg radix ds, rest) <- readWritten s
  , let n = digitsToInteger radix ds
  ]

-- An integer as it is written: whether it is negative, the radix, and the digits.
data WrittenInt = WrittenInt Bool Int String

-- The integer at the start of the string and the rest, as GHC reads every integer type. A
-- number with a fraction or an exponent is not an integer.
readWritten :: String -> [(WrittenInt, String)]
readWritten s = case dropWhile isSpaceChar s of
  '(':cs -> [(n, rest) | (n, more) <- readWritten cs, ')':rest <- [dropWhile isSpaceChar more]]
  '-':cs -> readNat True (dropWhile isSpaceChar cs)
  cs -> readNat False cs

readNat :: Bool -> String -> [(WrittenInt, String)]
readNat neg ('0':c:cs)
  | c == 'x' || c == 'X' = readRadix neg 16 c cs
  | c == 'o' || c == 'O' = readRadix neg 8 c cs
  | c == 'b' || c == 'B' = readRadix neg 2 c cs
readNat neg s = case span isDecDigit s of
  ([], _) -> []
  (_, '.':d:_) | isDecDigit d -> []
  (_, e:rest) | (e == 'e' || e == 'E') && startsExponent rest -> []
  (ds, rest) -> [(WrittenInt neg 10 ds, rest)]

startsExponent :: String -> Bool
startsExponent (c:d:_) | c == '-' || c == '+' = isDecDigit d
startsExponent (d:_) = isDecDigit d
startsExponent [] = False

-- `0x` without a digit after it is the number 0 and the rest `x`.
readRadix :: Bool -> Int -> Char -> String -> [(WrittenInt, String)]
readRadix neg radix c cs = case span (\d -> digitOf d < radix) cs of
  ([], _) -> [(WrittenInt neg 10 "0", c : cs)]
  (ds, rest) -> [(WrittenInt neg radix ds, rest)]

digitsToInt :: Int -> String -> Int
digitsToInt radix ds = listFoldl' (\acc d -> acc * radix + digitOf d) 0 ds

-- Gathers the digits in Ints below 2^62 before they join the exact integer.
digitsToInteger :: Int -> String -> Integer
digitsToInteger radix ds = gatherDigits radix (prim'quotInt 4611686018427387904 radix) 0 1 0 ds

-- The digits so far are `acc * unit + part`.
gatherDigits :: Int -> Int -> Integer -> Int -> Int -> String -> Integer
gatherDigits !radix !limit !acc !unit !part ds = case ds of
  [] -> joined
  d:rest
    | unit > limit -> let !acc' = joined in gatherDigits radix limit acc' radix (digitOf d) rest
    | otherwise -> gatherDigits radix limit acc (unit * radix) (part * radix + digitOf d) rest
  where joined = acc * prim'intToInteger unit + prim'intToInteger part

-- The value of a hexadecimal digit, and 16 for another character.
digitOf :: Char -> Int
digitOf c
  | c >= '0' && c <= '9' = prim'ord c - 48
  | c >= 'a' && c <= 'f' = prim'ord c - 87
  | c >= 'A' && c <= 'F' = prim'ord c - 55
  | otherwise = 16

isDecDigit :: Char -> Bool
isDecDigit c = c >= '0' && c <= '9'

instance Enum Int where
  succ x = if x == maxBound then prim'succError "Int" else x + 1
  pred x = if x == minBound then prim'predError "Int" else x - 1
  toEnum x = x
  fromEnum x = x
  enumFrom x = enumFromInt x
  enumFromThen x y = enumFromThenInt x y
  enumFromTo x y = enumFromToInt x y
  enumFromThenTo x y z = enumFromThenToInt x y z

instance Show Int where
  showsPrec d n = showParen (d > 6 && n < 0) (showString (prim'showInt n))
  show = prim'showInt

-- Integer ---------------------------------------------------------------------------

instance Eq Integer where
  (==) = prim'eqInteger

instance Ord Integer where
  (<) = prim'ltInteger
  (<=) = prim'leInteger
  x > y = prim'ltInteger y x
  x >= y = prim'leInteger y x
  compare x y = if prim'ltInteger x y then LT else if prim'eqInteger x y then EQ else GT

instance Num Integer where
  (+) = prim'addInteger
  (-) = prim'subInteger
  (*) = prim'mulInteger
  negate = prim'negInteger
  abs n = if n < 0 then prim'negInteger n else n
  signum n = if n < 0 then -1 else if n == 0 then 0 else 1
  fromInteger x = x

-- Two immediates divide as Ints.
instance Integral Integer where
  quot a b
    | prim'integerIsSmall a && prim'integerIsSmall b =
        prim'intToInteger (prim'quotInt (prim'integerSmallVal a) (prim'integerSmallVal b))
    | b == 0 = prim'divZeroError
    | otherwise = prim'quotInteger a b
  rem a b
    | prim'integerIsSmall a && prim'integerIsSmall b =
        prim'intToInteger (prim'remInt (prim'integerSmallVal a) (prim'integerSmallVal b))
    | b == 0 = prim'divZeroError
    | otherwise = prim'remInteger a b
  div a b
    | prim'integerIsSmall a && prim'integerIsSmall b =
        prim'intToInteger (prim'divInt (prim'integerSmallVal a) (prim'integerSmallVal b))
    | otherwise = fst (bigDivMod a b)
  mod a b
    | prim'integerIsSmall a && prim'integerIsSmall b =
        prim'intToInteger (prim'modInt (prim'integerSmallVal a) (prim'integerSmallVal b))
    | otherwise =
        let !r = rem a b
        in if r == 0 || (r < 0) == (b < 0) then r else r + b
  quotRem a b
    | prim'integerIsSmall a && prim'integerIsSmall b =
        if b == 0 then prim'divZeroError else (quot a b, rem a b)
    | otherwise = bigQuotRem a b
  divMod a b
    | prim'integerIsSmall a && prim'integerIsSmall b =
        if b == 0 then prim'divZeroError else (div a b, mod a b)
    | otherwise = bigDivMod a b
  toInteger x = x

instance Real Integer where
  toRational = prim'integerToDouble

instance Read Integer where
  readsPrec _ s = prim'readInteger s

instance Enum Integer where
  succ x = x + 1
  pred x = x - 1
  toEnum = prim'intToInteger
  fromEnum = prim'integerToIntWrap
  enumFrom x = integersBy 1 x
  enumFromThen x y = integersBy (y - x) x
  enumFromTo x y = integersUpBy 1 y x
  enumFromThenTo x y z = if y >= x then integersUpBy (y - x) z x else integersDownBy (y - x) z x

integersBy :: Integer -> Integer -> [Integer]
integersBy !step !n = n : integersBy step (n + step)

integersUpBy, integersDownBy :: Integer -> Integer -> Integer -> [Integer]
integersUpBy !step !end !n = if n > end then [] else n : integersUpBy step end (n + step)
integersDownBy !step !end !n = if n < end then [] else n : integersDownBy step end (n + step)

instance Show Integer where
  showsPrec d n = showParen (d > 6 && n < 0) (showString (prim'showInteger n))
  show = prim'showInteger

bigQuotRem :: Integer -> Integer -> (Integer, Integer)
bigQuotRem !a !b
  | b == 0 = prim'divZeroError
  | otherwise =
      let !q = prim'quotInteger a b
          !r = a - q * b
      in (q, r)

bigDivMod :: Integer -> Integer -> (Integer, Integer)
bigDivMod !a !b = case bigQuotRem a b of
  (q, r) ->
    if r == 0 || (r < 0) == (b < 0)
      then (q, r)
      else let { !q' = q - 1; !r' = r + b } in (q', r')

prim'showInteger :: Integer -> String
prim'showInteger n
  | prim'integerIsSmall n = prim'showInt (prim'integerSmallVal n)
  | otherwise = case prim'integerToDecimal n of
      !s -> decimalChars s (prim'decimalLen s - 1) ""

-- The characters at 0 .. i before the string.
decimalChars :: Decimal -> Int -> String -> String
decimalChars !s !i acc
  | i < 0 = acc
  | otherwise = let !c = prim'chr (prim'decimalByte s i) in decimalChars s (i - 1) (c : acc)

-- The low 64 bits.
prim'integerToIntWrap :: Integer -> Int
prim'integerToIntWrap n
  | prim'integerIsSmall n = prim'integerSmallVal n
  | otherwise = wrapBig n

wrapBig :: Integer -> Int
wrapBig !n
  | n < -9223372036854775808 || n >= 18446744073709551616 = wrapBig (snd (bigDivMod n 18446744073709551616))
  | n >= 9223372036854775808 = wrapBig (n - 18446744073709551616)
  | n >= 0 = prim'integerSmallVal (n - 4611686018427387904) + 4611686018427387904
  | otherwise = prim'integerSmallVal (n + 4611686018427387904) - 4611686018427387904

-- The unsigned number that the 64 bits write.
prim'wordBitsToInteger :: Int -> Integer
prim'wordBitsToInteger n =
  if n >= 0 then prim'intToInteger n else prim'intToInteger n + 18446744073709551616

prim'integerToDouble :: Integer -> Double
prim'integerToDouble n
  | prim'integerIsSmall n = prim'intToDouble (prim'integerSmallVal n)
  | n < 0 = negate (prim'integerToDouble (negate n))
  | otherwise = case leadingBits n of (m, e) -> scaleLeading e (prim'intToDouble m)

prim'integerToFloat :: Integer -> Float
prim'integerToFloat n
  | prim'integerIsSmall n = prim'intToFloat (prim'integerSmallVal n)
  | n < 0 = negate (prim'integerToFloat (negate n))
  | otherwise = case leadingBits n of
      (m, e) -> prim'doubleToFloat (scaleLeading e (prim'floatToDouble (prim'intToFloat m)))

prim'intToFloat :: Int -> Float
prim'intToFloat n = prim'doubleToFloat (prim'intToDouble (prim'stickyInt n))

-- (m, e) where n is m * 2^e for n >= 2^62 and m is below 2^62, except that the lowest bit of m
-- is one when any of the bits below it is one. A conversion of m to a floating-point format
-- then rounds as n does.
leadingBits :: Integer -> (Int, Int)
leadingBits !n =
  let !e = prim'integerBits n - 62
      !q = prim'shiftRInteger n e
      !m = prim'integerSmallVal q
  in (if prim'shiftLInteger q e == n then m else prim'orInt m 1, e)

-- m * 2^e, which is infinite from 2^1024 on.
scaleLeading :: Int -> Double -> Double
scaleLeading e m = scalePow2 (if e > 1000 then 1000 else e) m

instance Eq Word where
  (==) = prim'eqWord
  (/=) = prim'neWord

instance Ord Word where
  (<) = prim'ltWord
  (<=) = prim'leWord
  (>) = prim'gtWord
  (>=) = prim'geWord
  compare x y = if prim'ltWord x y then LT else if prim'eqWord x y then EQ else GT

instance Num Word where
  (+) = prim'addWord
  (-) = prim'subWord
  (*) = prim'mulWord
  negate = prim'negWord
  abs x = x
  signum x = if x == 0 then 0 else 1
  fromInteger n = prim'narrowWord (prim'integerToIntWrap n)

instance Integral Word where
  quot = prim'quotWord
  rem = prim'remWord
  div = prim'divWord
  mod = prim'modWord
  quotRem a b = if b == 0 then prim'divZeroError else (prim'quotWord a b, prim'remWord a b)
  divMod a b = if b == 0 then prim'divZeroError else (prim'divWord a b, prim'modWord a b)
  toInteger x = prim'wordBitsToInteger (prim'wordToInt x)

instance Real Word where
  toRational x = prim'wordBitsToDouble (prim'wordToInt x)

instance Bounded Word where
  minBound = 0
  maxBound = 18446744073709551615

instance Enum Word where
  succ x = if x == maxBound then prim'succError "Word" else x + 1
  pred x = if x == minBound then prim'predError "Word" else x - 1
  toEnum n = if n < 0 then prim'toEnumError "Word" n "(0,18446744073709551615)" else prim'narrowWord n
  fromEnum x =
    let n = prim'wordToInt x
    in if n < 0 then prim'fromEnumError "Word" (prim'showWordBits n) else n
  enumFrom x = enumFromTo x maxBound
  enumFromThen x y = enumFromThenTo x y (if y >= x then maxBound else minBound)
  enumFromTo x y = map unflip (enumFromToInt (flipTop x) (flipTop y))
    where
      flipTop w = prim'flipTopBit (prim'wordToInt w)
      unflip n = prim'narrowWord (prim'flipTopBit n)
  enumFromThenTo x y z = map unflip (enumFromThenToInt (flipTop x) (flipTop y) (flipTop z))
    where
      flipTop w = prim'flipTopBit (prim'wordToInt w)
      unflip n = prim'narrowWord (prim'flipTopBit n)

instance Show Word where
  showsPrec _ x = showString (prim'showWordBits (prim'wordToInt x))

instance Read Word where
  readsPrec _ s = [(prim'narrowWord n, rest) | (n, rest) <- prim'readInt s]

-- The unsigned number that the 64 bits write, rounded once. Beyond 2^63, the lowest bit is
-- kept in the half, so that the rounding still sees whether anything is below it.
prim'wordBitsToDouble :: Int -> Double
prim'wordBitsToDouble n =
  if n >= 0 then prim'intToDouble n else 2.0 * prim'intToDouble (prim'halfWordBits n)

prim'wordBitsToFloat :: Int -> Float
prim'wordBitsToFloat n =
  if n >= 0 then prim'intToFloat n else 2.0 * prim'intToFloat (prim'halfWordBits n)

prim'halfWordBits :: Int -> Int
prim'halfWordBits n = prim'orInt (prim'lshrWord n 1) (prim'andInt n 1)

instance Eq Double where
  (==) = prim'eqDouble
  (/=) = prim'neDouble

instance Ord Double where
  (<) = prim'ltDouble
  (<=) = prim'leDouble
  (>) = prim'gtDouble
  (>=) = prim'geDouble
  compare x y = if prim'ltDouble x y then LT else if prim'eqDouble x y then EQ else GT

instance Num Double where
  (+) = prim'addDouble
  (-) = prim'subDouble
  (*) = prim'mulDouble
  negate = prim'negDouble
  abs = prim'absDouble
  signum x = if x > 0.0 then 1.0 else if x < 0.0 then -1.0 else 0.0
  fromInteger = prim'integerToDouble

instance Fractional Double where
  (/) = prim'divDouble
  fromRational x = x

instance Real Double where
  toRational x = x

instance Floating Double where
  pi = 3.141592653589793
  sqrt = prim'sqrtDouble
  exp = expDouble
  log = logDouble
  x ** y
    | y == 0.0 = 1.0
    | x == 0.0 = if y > 0.0 then 0.0 else 1.0 / 0.0
    | otherwise = expDouble (y * logDouble x)
  sin = sinDouble
  cos = cosDouble
  atan = atanDouble
  asin x = atanDouble (x / prim'sqrtDouble (1.0 - x * x))
  acos x = pi / 2.0 - asin x

instance Read Double where
  readsPrec _ s = readSignedDouble (dropWhile isSpaceChar s)

readSignedDouble :: String -> [(Double, String)]
readSignedDouble ('-':cs) = [ (negate x, rest) | (x, rest) <- readUnsignedDouble cs ]
readSignedDouble cs = readUnsignedDouble cs

readUnsignedDouble :: String -> [(Double, String)]
readUnsignedDouble s = case span (\c -> c >= '0' && c <= '9') s of
  ("", _) -> []
  (intPart, rest) ->
    let whole = listFoldl (\acc d -> acc * 10.0 + prim'intToDouble (prim'ord d - 48)) 0.0 intPart
    in case rest of
      ('.':more) -> case span (\c -> c >= '0' && c <= '9') more of
        ("", _) -> [(whole, rest)]
        (fracPart, rest2) ->
          let frac = fst (listFoldl (\(acc, w) d -> (acc + prim'intToDouble (prim'ord d - 48) * w, w * 0.1)) (0.0, 0.1) fracPart)
          in [(whole + frac, rest2)]
      _ -> [(whole, rest)]

ln2 :: Double
ln2 = 0.6931471805599453

expDouble :: Double -> Double
expDouble x
  | x == 0.0 = 1.0
  | x > 709.78 = 1.0 / 0.0
  | x < (-745.0) = 0.0
  | otherwise =
      let k = prim'roundDouble (x / ln2)
          r = x - prim'intToDouble k * ln2
          t = expSeries 1 1.0 1.0 r
      in scalePow2 k t

expSeries :: Int -> Double -> Double -> Double -> Double
expSeries n term acc r
  | n > 20 = acc
  | otherwise =
      let term' = term * r / prim'intToDouble n
      in expSeries (n + 1) term' (acc + term') r

scalePow2 :: Int -> Double -> Double
scalePow2 k x
  | k == 0 = x
  | k > 0 = scalePow2 (k - 1) (x * 2.0)
  | otherwise = scalePow2 (k + 1) (x * 0.5)

logDouble :: Double -> Double
logDouble x
  | x < 0.0 = 0.0 / 0.0
  | x == 0.0 = (-1.0) / 0.0
  | x == 1.0 = 0.0
  | otherwise =
      let (m, k) = normLog x 0
          y = (m - 1.0) / (m + 1.0)
          y2 = y * y
          s = 2.0 * y * logSeries 1 1.0 1.0 y2
      in s + prim'intToDouble k * ln2

normLog :: Double -> Int -> (Double, Int)
normLog m k
  | m >= 1.4142135623730951 = normLog (m * 0.5) (k + 1)
  | m < 0.7071067811865476 = normLog (m * 2.0) (k - 1)
  | otherwise = (m, k)

logSeries :: Int -> Double -> Double -> Double -> Double
logSeries n term acc y2
  | n > 25 = acc
  | otherwise =
      let term' = term * y2
          d = prim'intToDouble (2 * n + 1)
      in logSeries (n + 1) term' (acc + term' / d) y2

wrapPi :: Double -> Double
wrapPi x =
  let twoPi = 6.283185307179586
      k = prim'roundDouble (x / twoPi)
  in x - prim'intToDouble k * twoPi

sinDouble :: Double -> Double
sinDouble x
  | x == 0.0 = 0.0
  | otherwise =
      let r = wrapPi x
      in sinSeries 1 r r (r * r)

sinSeries :: Int -> Double -> Double -> Double -> Double
sinSeries n term acc r2
  | n > 14 = acc
  | otherwise =
      let d = prim'intToDouble (2 * n * (2 * n + 1))
          term' = negate term * r2 / d
      in sinSeries (n + 1) term' (acc + term') r2

cosDouble :: Double -> Double
cosDouble x
  | x == 0.0 = 1.0
  | otherwise =
      let r = wrapPi x
      in cosSeries 1 1.0 1.0 (r * r)

cosSeries :: Int -> Double -> Double -> Double -> Double
cosSeries n term acc r2
  | n > 14 = acc
  | otherwise =
      let d = prim'intToDouble ((2 * n - 1) * (2 * n))
          term' = negate term * r2 / d
      in cosSeries (n + 1) term' (acc + term') r2

atanDouble :: Double -> Double
atanDouble x
  | x < 0.0 = negate (atanDouble (negate x))
  | x > 1.0 = (pi / 2.0) - atanDouble (1.0 / x)
  | x > 0.41421356237309503 = (pi / 4.0) + atanSmall ((x - 1.0) / (x + 1.0))
  | otherwise = atanSmall x

atanSmall :: Double -> Double
atanSmall x = atanSeries 1 x x (x * x)

atanSeries :: Int -> Double -> Double -> Double -> Double
atanSeries n term acc x2
  | n > 18 = acc
  | otherwise =
      let term' = negate term * x2
          d = prim'intToDouble (2 * n + 1)
      in atanSeries (n + 1) term' (acc + term' / d) x2

instance Show Double where
  showsPrec d x
    | x < 0.0 || isNegativeZero x = showParen (d > 6) (showString (prim'showDouble x))
    | otherwise = showString (prim'showDouble x)

-- A Float is a Double that binary32 can represent (ADR 0169). One operation on such values
-- in binary64, rounded to binary32, gives the correctly rounded binary32 result.

prim'viaDouble :: (Double -> Double) -> Float -> Float
prim'viaDouble f x = prim'doubleToFloat (f (prim'floatToDouble x))

instance Eq Float where
  x == y = prim'eqDouble (prim'floatToDouble x) (prim'floatToDouble y)
  x /= y = prim'neDouble (prim'floatToDouble x) (prim'floatToDouble y)

instance Ord Float where
  x < y = prim'ltDouble (prim'floatToDouble x) (prim'floatToDouble y)
  x <= y = prim'leDouble (prim'floatToDouble x) (prim'floatToDouble y)
  x > y = prim'gtDouble (prim'floatToDouble x) (prim'floatToDouble y)
  x >= y = prim'geDouble (prim'floatToDouble x) (prim'floatToDouble y)
  compare x y = compare (prim'floatToDouble x) (prim'floatToDouble y)

instance Num Float where
  x + y = prim'doubleToFloat (prim'addDouble (prim'floatToDouble x) (prim'floatToDouble y))
  x - y = prim'doubleToFloat (prim'subDouble (prim'floatToDouble x) (prim'floatToDouble y))
  x * y = prim'doubleToFloat (prim'mulDouble (prim'floatToDouble x) (prim'floatToDouble y))
  negate x = prim'doubleToFloat (prim'negDouble (prim'floatToDouble x))
  abs x = prim'doubleToFloat (prim'absDouble (prim'floatToDouble x))
  signum = prim'viaDouble signum
  fromInteger = prim'integerToFloat

-- An Int that converts to binary64 exactly and rounds to the same binary32 value as n.
-- Beyond 2^53, the low 10 bits are replaced by making the bit above them odd, which keeps
-- the value on the same side of every midpoint between two Floats.
prim'stickyInt :: Int -> Int
prim'stickyInt n
  | (-9007199254740992) <= n && n <= 9007199254740992 = n
  | prim'remInt n 1024 == 0 = n
  | otherwise =
      let q = prim'quotInt n 1024
      in 1024 * (if prim'remInt q 2 /= 0 then q else if n < 0 then q - 1 else q + 1)

instance Fractional Float where
  x / y = prim'doubleToFloat (prim'divDouble (prim'floatToDouble x) (prim'floatToDouble y))
  fromRational x = prim'doubleToFloat x

instance Real Float where
  toRational x = prim'floatToDouble x

instance Floating Float where
  pi = 3.1415927
  sqrt = prim'viaDouble prim'sqrtDouble
  exp = prim'viaDouble exp
  log = prim'viaDouble log
  x ** y = prim'doubleToFloat (prim'floatToDouble x ** prim'floatToDouble y)
  logBase x y = prim'doubleToFloat (logBase (prim'floatToDouble x) (prim'floatToDouble y))
  sin = prim'viaDouble sin
  cos = prim'viaDouble cos
  tan = prim'viaDouble tan
  asin = prim'viaDouble asin
  acos = prim'viaDouble acos
  atan = prim'viaDouble atan
  sinh = prim'viaDouble sinh
  cosh = prim'viaDouble cosh
  tanh = prim'viaDouble tanh
  asinh = prim'viaDouble asinh
  acosh = prim'viaDouble acosh
  atanh = prim'viaDouble atanh

instance RealFloat Float where
  isNaN x = isNaN (prim'floatToDouble x)
  isInfinite x = isInfinite (prim'floatToDouble x)
  isNegativeZero x = isNegativeZero (prim'floatToDouble x)

instance Read Float where
  readsPrec d s = [ (prim'doubleToFloat x, rest) | (x, rest) <- readsPrec d s ]

instance Show Float where
  showsPrec d x
    | x < 0.0 || isNegativeZero x = showParen (d > 6) (showString (prim'showFloat x))
    | otherwise = showString (prim'showFloat x)

instance Eq Char where
  (==) = prim'eqChar
  (/=) = prim'neChar

instance Ord Char where
  (<) = prim'ltChar
  (<=) = prim'leChar
  (>) = prim'gtChar
  (>=) = prim'geChar
  compare x y = compare (prim'ord x) (prim'ord y)

instance Enum Char where
  succ c = if c == maxBound then error "Prelude.Enum.Char.succ: bad argument" else prim'chr (prim'ord c + 1)
  pred c = if c == minBound then error "Prelude.Enum.Char.pred: bad argument" else prim'chr (prim'ord c - 1)
  toEnum = charFromInt
  fromEnum = prim'ord
  -- The numbers between two characters are in range.
  enumFrom x = enumFromTo x maxBound
  enumFromTo x y = map prim'chr (enumFromToInt (prim'ord x) (prim'ord y))
  enumFromThen x y = enumFromThenTo x y (if y >= x then maxBound else minBound)
  enumFromThenTo x y z = map prim'chr (enumFromThenToInt (prim'ord x) (prim'ord y) (prim'ord z))

-- `chr` of `Data.Char`. Surrogates are characters; `prim'chr` does not check (ADR 0190).
charFromInt :: Int -> Char
charFromInt n
  | prim'ltInt n 0 = charError n
  | prim'gtInt n 1114111 = charError n
  | otherwise = prim'chr n

charError :: Int -> Char
charError n = error ("Prelude.chr: bad argument: " ++ showsPrec 9 n "")

instance Bounded Char where
  minBound = prim'chr 0
  maxBound = prim'chr 1114111

instance Read Char where
  readsPrec _ ('\'':'\\':c:'\'':rs) =
    let ch = case c of { 'n' -> '\n'; 't' -> '\t'; 'r' -> '\r'; '\\' -> '\\'; '\'' -> '\''; _ -> c }
    in [(ch, rs)]
  readsPrec _ ('\'':c:'\'':rs) = [(c, rs)]
  readsPrec _ _ = []

instance Show Char where
  showsPrec _ c s = '\'' : showLitChar c ('\'' : s)
  showList cs s = '"' : showLitString cs ('"' : s)

instance Eq Bool where
  True == True = True
  False == False = True
  _ == _ = False

instance Ord Bool where
  compare x y = compare (boolIndex x) (boolIndex y)

instance Enum Bool where
  toEnum 0 = False
  toEnum 1 = True
  toEnum _ = error "Prelude.Enum.Bool.toEnum: bad argument"
  succ False = True
  succ True = error "Prelude.Enum.Bool.succ: bad argument"
  pred True = False
  pred False = error "Prelude.Enum.Bool.pred: bad argument"
  fromEnum False = 0
  fromEnum True = 1
  enumFrom x = enumFromTo x True
  enumFromThen x y = enumFromThenTo x y (fromEnum y >= fromEnum x)

instance Bounded Bool where
  minBound = False
  maxBound = True

instance Read Bool where
  readsPrec _ s = case dropWhile isSpaceChar s of
    ('T':'r':'u':'e':rs) -> [(True, rs)]
    ('F':'a':'l':'s':'e':rs) -> [(False, rs)]
    _ -> []

instance Show Bool where
  showsPrec _ True = showString "True"
  showsPrec _ False = showString "False"

instance Eq Ordering where
  x == y = orderingIndex x == orderingIndex y

instance Ord Ordering where
  compare x y = compare (orderingIndex x) (orderingIndex y)

instance Enum Ordering where
  toEnum 0 = LT
  toEnum 1 = EQ
  toEnum 2 = GT
  toEnum _ = error "Prelude.Enum.Ordering.toEnum: bad argument"
  succ LT = EQ
  succ EQ = GT
  succ GT = error "Prelude.Enum.Ordering.succ: bad argument"
  pred GT = EQ
  pred EQ = LT
  pred LT = error "Prelude.Enum.Ordering.pred: bad argument"
  fromEnum = orderingIndex
  enumFrom x = enumFromTo x GT
  enumFromThen x y = enumFromThenTo x y (if fromEnum y >= fromEnum x then GT else LT)

instance Bounded Ordering where
  minBound = LT
  maxBound = GT

instance Show Ordering where
  showsPrec _ LT = showString "LT"
  showsPrec _ EQ = showString "EQ"
  showsPrec _ GT = showString "GT"

instance Semigroup Ordering where
  LT <> _ = LT
  EQ <> y = y
  GT <> _ = GT

instance Monoid Ordering where
  mempty = EQ

instance Eq () where
  _ == _ = True

instance Ord () where
  compare _ _ = EQ

instance Enum () where
  toEnum 0 = ()
  toEnum _ = error "Prelude.Enum.().toEnum: bad argument"
  succ _ = error "Prelude.Enum.().succ: bad argument"
  pred _ = error "Prelude.Enum.().pred: bad argument"
  fromEnum () = 0
  enumFrom x = enumFromTo x ()
  enumFromThen x y = enumFromThenTo x y ()

instance Bounded () where
  minBound = ()
  maxBound = ()

instance Show () where
  showsPrec _ _ = showString "()"

-- Lists, Maybe, Either, tuples ---------------------------------------------------------

instance Eq a => Eq [a] where
  [] == [] = True
  -- `&&` would not make the recursion a tail call, and wasm would run out of stack.
  (x:xs) == (y:ys) = if x == y then xs == ys else False
  _ == _ = False

instance Ord a => Ord [a] where
  compare [] [] = EQ
  compare [] (_:_) = LT
  compare (_:_) [] = GT
  compare (x:xs) (y:ys) = case compare x y of { EQ -> compare xs ys; r -> r }

instance Show a => Show [a] where
  showsPrec _ xs = showList xs

instance Read a => Read [a] where
  readsPrec _ = readList

instance Semigroup [a] where
  (<>) = (++)

instance Monoid [a] where
  mempty = []

instance Functor [] where
  fmap = map

instance Applicative [] where
  pure x = [x]
  fs <*> xs = concatMap (\f -> map f xs) fs

instance Monad [] where
  xs >>= f = concatMap f xs

instance MonadFail [] where
  fail _ = []

instance Foldable [] where
  foldr = listFoldr
  foldl = listFoldl
  foldl' = listFoldl'
  foldr1 = listFoldr1 "Prelude.foldr1: empty list"
  foldl1 = listFoldl1 "Prelude.foldl1: empty list"
  toList x = x
  null = listNull
  length = listLength
  elem = listElem

instance Traversable [] where
  traverse _ [] = pure []
  traverse f (x:xs) = (:) <$> f x <*> traverse f xs

instance Eq a => Eq (Maybe a) where
  Nothing == Nothing = True
  Just x == Just y = x == y
  _ == _ = False

instance Ord a => Ord (Maybe a) where
  compare Nothing Nothing = EQ
  compare Nothing (Just _) = LT
  compare (Just _) Nothing = GT
  compare (Just x) (Just y) = compare x y

instance Show a => Show (Maybe a) where
  showsPrec _ Nothing = showString "Nothing"
  showsPrec d (Just x) = showParen (d > 10) (showString "Just " . showsPrec 11 x)

instance Functor Maybe where
  fmap _ Nothing = Nothing
  fmap f (Just x) = Just (f x)

instance Applicative Maybe where
  pure = Just
  Just f <*> m = fmap f m
  Nothing <*> _ = Nothing

instance Monad Maybe where
  (Just x) >>= k = k x
  Nothing >>= _ = Nothing

instance MonadFail Maybe where
  fail _ = Nothing

instance Foldable Maybe where
  foldMap _ Nothing = mempty
  foldMap f (Just x) = f x
  foldr _ z Nothing = z
  foldr f z (Just x) = f x z
  foldl _ z Nothing = z
  foldl f z (Just x) = f z x

instance Traversable Maybe where
  traverse _ Nothing = pure Nothing
  traverse f (Just x) = Just <$> f x

instance (Eq a, Eq b) => Eq (Either a b) where
  Left x == Left y = x == y
  Right x == Right y = x == y
  _ == _ = False

instance (Ord a, Ord b) => Ord (Either a b) where
  compare (Left x) (Left y) = compare x y
  compare (Left _) (Right _) = LT
  compare (Right _) (Left _) = GT
  compare (Right x) (Right y) = compare x y

instance (Show a, Show b) => Show (Either a b) where
  showsPrec d (Left x) = showParen (d > 10) (showString "Left " . showsPrec 11 x)
  showsPrec d (Right x) = showParen (d > 10) (showString "Right " . showsPrec 11 x)

instance Functor (Either e) where
  fmap _ (Left e) = Left e
  fmap f (Right x) = Right (f x)

instance Applicative (Either e) where
  pure = Right
  Left e <*> _ = Left e
  Right f <*> r = fmap f r

instance Monad (Either e) where
  Left e >>= _ = Left e
  Right x >>= k = k x

instance Foldable (Either a) where
  foldMap _ (Left _) = mempty
  foldMap f (Right y) = f y
  foldr _ z (Left _) = z
  foldr f z (Right y) = f y z
  foldl _ z (Left _) = z
  foldl f z (Right y) = f z y

instance Traversable (Either a) where
  traverse _ (Left x) = pure (Left x)
  traverse f (Right y) = Right <$> f y

instance (Eq a, Eq b) => Eq (a, b) where
  (a, b) == (c, d) = a == c && b == d

instance (Ord a, Ord b) => Ord (a, b) where
  compare (a, b) (c, d) = case compare a c of { EQ -> compare b d; r -> r }

instance (Show a, Show b) => Show (a, b) where
  showsPrec _ (a, b) s = '(' : shows a (',' : shows b (')' : s))

instance Functor ((,) a) where
  fmap f (x, y) = (x, f y)

instance (Eq a, Eq b, Eq c) => Eq (a, b, c) where
  (a, b, c) == (d, e, f) = a == d && b == e && c == f

instance (Ord a, Ord b, Ord c) => Ord (a, b, c) where
  compare (a, b, c) (d, e, f) = case compare a d of { EQ -> case compare b e of { EQ -> compare c f; r -> r }; r -> r }

instance (Show a, Show b, Show c) => Show (a, b, c) where
  showsPrec _ (a, b, c) s = '(' : shows a (',' : shows b (',' : shows c (')' : s)))

instance (Eq a1, Eq a2, Eq a3, Eq a4) => Eq (a1, a2, a3, a4) where
  (a1, a2, a3, a4) == (b1, b2, b3, b4) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4

instance (Ord a1, Ord a2, Ord a3, Ord a4) => Ord (a1, a2, a3, a4) where
  compare (a1, a2, a3, a4) (b1, b2, b3, b4) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> compare a4 b4; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5) => Eq (a1, a2, a3, a4, a5) where
  (a1, a2, a3, a4, a5) == (b1, b2, b3, b4, b5) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5) => Ord (a1, a2, a3, a4, a5) where
  compare (a1, a2, a3, a4, a5) (b1, b2, b3, b4, b5) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> compare a5 b5; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6) => Eq (a1, a2, a3, a4, a5, a6) where
  (a1, a2, a3, a4, a5, a6) == (b1, b2, b3, b4, b5, b6) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6) => Ord (a1, a2, a3, a4, a5, a6) where
  compare (a1, a2, a3, a4, a5, a6) (b1, b2, b3, b4, b5, b6) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> compare a6 b6; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7) => Eq (a1, a2, a3, a4, a5, a6, a7) where
  (a1, a2, a3, a4, a5, a6, a7) == (b1, b2, b3, b4, b5, b6, b7) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7) => Ord (a1, a2, a3, a4, a5, a6, a7) where
  compare (a1, a2, a3, a4, a5, a6, a7) (b1, b2, b3, b4, b5, b6, b7) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> compare a7 b7; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8) => Eq (a1, a2, a3, a4, a5, a6, a7, a8) where
  (a1, a2, a3, a4, a5, a6, a7, a8) == (b1, b2, b3, b4, b5, b6, b7, b8) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8) => Ord (a1, a2, a3, a4, a5, a6, a7, a8) where
  compare (a1, a2, a3, a4, a5, a6, a7, a8) (b1, b2, b3, b4, b5, b6, b7, b8) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> compare a8 b8; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9) == (b1, b2, b3, b4, b5, b6, b7, b8, b9) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9) where
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9) (b1, b2, b3, b4, b5, b6, b7, b8, b9) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> compare a9 b9; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) where
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> compare a10 b10; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10, Eq a11) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10 && a11 == b11

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10, Ord a11) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) where
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> case compare a10 b10 of { EQ -> compare a11 b11; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10, Eq a11, Eq a12) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10 && a11 == b11 && a12 == b12

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10, Ord a11, Ord a12) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) where
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> case compare a10 b10 of { EQ -> case compare a11 b11 of { EQ -> compare a12 b12; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10, Eq a11, Eq a12, Eq a13) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10 && a11 == b11 && a12 == b12 && a13 == b13

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10, Ord a11, Ord a12, Ord a13) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) where
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> case compare a10 b10 of { EQ -> case compare a11 b11 of { EQ -> case compare a12 b12 of { EQ -> compare a13 b13; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10, Eq a11, Eq a12, Eq a13, Eq a14) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10 && a11 == b11 && a12 == b12 && a13 == b13 && a14 == b14

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10, Ord a11, Ord a12, Ord a13, Ord a14) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) where
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> case compare a10 b10 of { EQ -> case compare a11 b11 of { EQ -> case compare a12 b12 of { EQ -> case compare a13 b13 of { EQ -> compare a14 b14; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10, Eq a11, Eq a12, Eq a13, Eq a14, Eq a15) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10 && a11 == b11 && a12 == b12 && a13 == b13 && a14 == b14 && a15 == b15

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10, Ord a11, Ord a12, Ord a13, Ord a14, Ord a15) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) where
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> case compare a10 b10 of { EQ -> case compare a11 b11 of { EQ -> case compare a12 b12 of { EQ -> case compare a13 b13 of { EQ -> case compare a14 b14 of { EQ -> compare a15 b15; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

-- IO -----------------------------------------------------------------------------------

instance Functor IO where
  fmap f m = prim'ioBind m (\x -> prim'ioPure (f x))

instance Applicative IO where
  pure = prim'ioPure
  mf <*> mx = prim'ioBind mf (\f -> prim'ioBind mx (\x -> prim'ioPure (f x)))

instance Monad IO where
  (>>=) = prim'ioBind
  (>>) = prim'ioThen
  return = prim'ioPure

instance MonadFail IO where
  fail s = prim'error s

-- Functions ----------------------------------------------------------------------------

error :: String -> a
error s = prim'error s

undefined :: a
undefined = prim'error "Prelude.undefined"

seq :: a -> b -> b
seq a b = prim'seq a b

($!) :: (a -> b) -> a -> b
f $! x = prim'seq x (f x)

print :: Show a => a -> IO ()
print x = putStrLn (show x)

shows :: Show a => a -> ShowS
shows x = showsPrec 0 x

showString :: String -> ShowS
showString s r = s ++ r

showChar :: Char -> ShowS
showChar c r = c : r

showParen :: Bool -> ShowS -> ShowS
showParen b p = if b then showChar '(' . p . showChar ')' else p

showListWith :: (a -> ShowS) -> [a] -> ShowS
showListWith _ [] s = '[' : ']' : s
showListWith showx (x:xs) s = '[' : showx x (showl xs)
  where
    showl [] = ']' : s
    showl (y:ys) = ',' : showx y (showl ys)

showLitChar :: Char -> ShowS
showLitChar c s
  | c == '\'' = '\\' : '\'' : s
  | otherwise = showLitStringChar c s

showLitString :: String -> ShowS
showLitString [] s = s
showLitString (c:cs) s
  | c == '"' = '\\' : '"' : showLitString cs s
  | otherwise = showLitStringChar c (showLitString cs s)

showLitStringChar :: Char -> ShowS
showLitStringChar c s
  | c == '\\' = '\\' : '\\' : s
  | c == '\n' = '\\' : 'n' : s
  | c == '\t' = '\\' : 't' : s
  | prim'ord c < 32 || prim'ord c == 127 = '\\' : showString (prim'showInt (prim'ord c)) s
  | prim'ord c > 127 = '\\' : showString (prim'showInt (prim'ord c)) (protectEsc s)
  | otherwise = c : s

protectEsc :: String -> String
protectEsc s = case s of
  (c:_) | prim'ord c >= 48 && prim'ord c <= 57 -> '\\' : '&' : s
  _ -> s

boolIndex :: Bool -> Int
boolIndex False = 0
boolIndex True = 1

orderingIndex :: Ordering -> Int
orderingIndex LT = 0
orderingIndex EQ = 1
orderingIndex GT = 2

(<$>) :: Functor f => (a -> b) -> f a -> f b
f <$> x = fmap f x

(<$) :: Functor f => a -> f b -> f a
x <$ m = fmap (const x) m

(=<<) :: Monad m => (a -> m b) -> m a -> m b
f =<< m = m >>= f

realToFrac :: (Real a, Fractional b) => a -> b
realToFrac x = fromRational (toRational x)

mapM_ :: Monad m => (a -> m b) -> [a] -> m ()
mapM_ _ [] = return ()
mapM_ f (x:xs) = f x >> mapM_ f xs

sequence_ :: Monad m => [m a] -> m ()
sequence_ ms = mapM_ id ms

-- Where both types are builtin number types, the lowering converts directly (ADR 0175).
fromIntegral :: (Integral a, Num b) => a -> b
fromIntegral x = fromInteger (toInteger x)

even, odd :: Integral a => a -> Bool
even n = n `rem` 2 == 0
odd n = not (even n)

-- The first argument is the message for an empty list.
listFoldr1, listFoldl1 :: String -> (a -> a -> a) -> [a] -> a
listFoldr1 _ _ [x] = x
listFoldr1 e f (x:xs) = f x (listFoldr1 e f xs)
listFoldr1 e _ [] = error e
listFoldl1 _ f (x:xs) = listFoldl f x xs
listFoldl1 e _ [] = error e

listMaximum :: Ord a => [a] -> a
listMaximum (x:xs) = listFoldl' max x xs
listMaximum [] = error "Prelude.maximum: empty list"

listMinimum :: Ord a => [a] -> a
listMinimum (x:xs) = listFoldl' min x xs
listMinimum [] = error "Prelude.minimum: empty list"

flip :: (a -> b -> c) -> b -> a -> c
flip f x y = f y x

curry :: ((a, b) -> c) -> a -> b -> c
curry f x y = f (x, y)

uncurry :: (a -> b -> c) -> (a, b) -> c
uncurry f p = f (fst p) (snd p)

maybe :: b -> (a -> b) -> Maybe a -> b
maybe d _ Nothing = d
maybe _ f (Just x) = f x

either :: (a -> c) -> (b -> c) -> Either a b -> c
either f _ (Left x) = f x
either _ g (Right y) = g y

concat :: [[a]] -> [a]
concat xss = concatMap id xss

concatMap :: (a -> [b]) -> [a] -> [b]
concatMap _ [] = []
concatMap f (x:xs) = case f x of
  -- A loop over the empty lists: a list comprehension may skip many elements.
  [] -> concatMap f xs
  ys -> ys ++ concatMap f xs

-- The recursion is in a branch of `if`: as an operand of `||` or `&&` it would not be a tail
-- call, and wasm would run out of stack at some thousands of elements.
listElem :: Eq a => a -> [a] -> Bool
listElem _ [] = False
listElem x (y:ys) = if x == y then True else listElem x ys

notElem :: Eq a => a -> [a] -> Bool
notElem x ys = not (listElem x ys)

lookup :: Eq a => a -> [(a, b)] -> Maybe b
lookup _ [] = Nothing
lookup k ((k', v):rest) = if k == k' then Just v else lookup k rest

replicate :: Int -> a -> [a]
replicate n x = if n <= 0 then [] else x : replicate (n - 1) x

and, or :: [Bool] -> Bool
and = listAll id
or = listAny id

any, all :: (a -> Bool) -> [a] -> Bool
any = listAny
all = listAll

listAny, listAll :: (a -> Bool) -> [a] -> Bool
listAny _ [] = False
listAny p (x:xs) = if p x then True else listAny p xs
listAll _ [] = True
listAll p (x:xs) = if p x then listAll p xs else False

last :: [a] -> a
last [x] = x
last (_:xs) = last xs
last [] = error "Prelude.last: empty list"

init :: [a] -> [a]
init [_] = []
init (x:xs) = x : init xs
init [] = error "Prelude.init: empty list"

takeWhile, dropWhile :: (a -> Bool) -> [a] -> [a]
takeWhile _ [] = []
takeWhile p (x:xs) = if p x then x : takeWhile p xs else []
dropWhile _ [] = []
dropWhile p (x:xs) = if p x then dropWhile p xs else x : xs

span, break :: (a -> Bool) -> [a] -> ([a], [a])
span _ [] = ([], [])
span p (x:xs) = if p x then (case span p xs of (ys, zs) -> (x : ys, zs)) else ([], x : xs)
break p xs = span (not . p) xs

splitAt :: Int -> [a] -> ([a], [a])
splitAt n xs = (take n xs, drop n xs)

unzip :: [(a, b)] -> ([a], [b])
unzip ps = (map fst ps, map snd ps)

zip3 :: [a] -> [b] -> [c] -> [(a, b, c)]
zip3 (a:as) (b:bs) (c:cs) = (a, b, c) : zip3 as bs cs
zip3 _ _ _ = []

lines :: String -> [String]
lines [] = []
lines s = case break (== '\n') s of
  (l, []) -> [l]
  (l, _:rest) -> l : lines rest

unlines :: [String] -> String
unlines ls = concatMap (\l -> l ++ "\n") ls

words :: String -> [String]
words s = case dropWhile isSpaceChar s of
  [] -> []
  s' -> case break isSpaceChar s' of (w, rest) -> w : words rest

unwords :: [String] -> String
unwords [] = ""
unwords [w] = w
unwords (w:ws) = w ++ ' ' : unwords ws

isSpaceChar :: Char -> Bool
isSpaceChar c = c == ' ' || c == '\t' || c == '\n' || c == '\r'

until :: (a -> Bool) -> (a -> a) -> a -> a
until p f x = if p x then x else until p f (f x)

asTypeOf :: a -> a -> a
asTypeOf x _ = x

(^) :: (Num a, Integral b) => a -> b -> a
x ^ n
  | n < 0 = error "Negative exponent"
  | n == 0 = 1
  | otherwise = power x n

-- x to the power n > 0 by squaring. The order of the multiplications is that of GHC, which
-- decides how a Double is rounded.
power :: (Num a, Integral b) => a -> b -> a
power x n
  | even n = power (x * x) (n `quot` 2)
  | n == 1 = x
  | otherwise = powerTimes (x * x) (n `quot` 2) x

powerTimes :: (Num a, Integral b) => a -> b -> a -> a
powerTimes x n acc
  | even n = powerTimes (x * x) (n `quot` 2) acc
  | n == 1 = x * acc
  | otherwise = powerTimes (x * x) (n `quot` 2) (x * acc)

gcd :: Integral a => a -> a -> a
gcd a b = if b == 0 then abs a else gcd b (a `rem` b)

lcm :: Integral a => a -> a -> a
lcm a b = if a == 0 || b == 0 then 0 else abs ((a `quot` gcd a b) * b)

subtract :: Num a => a -> a -> a
subtract x y = y - x

-- Arithmetic sequences ([a ..], [a .. b], [a, b ..], [a, b .. c]) -------------------

-- Each sequence ends at the last value that an Int can hold.
enumFromInt :: Int -> [Int]
enumFromInt n = enumFromToInt n maxBound

enumFromToInt :: Int -> Int -> [Int]
enumFromToInt n m = if n > m then [] else enumUpTo n m

-- For n <= m. The end is tested before the addition, which would overflow at maxBound.
enumUpTo :: Int -> Int -> [Int]
enumUpTo !n !m = n : (if n == m then [] else let !n' = n + 1 in enumUpTo n' m)

enumFromThenInt :: Int -> Int -> [Int]
enumFromThenInt n n' = enumFromThenToInt n n' (if n' >= n then maxBound else minBound)

enumFromThenToInt :: Int -> Int -> Int -> [Int]
enumFromThenToInt n n' m
  | n' >= n = if n' > m then (if n > m then [] else [n]) else n : enumUpBy (n' - n) (m - (n' - n)) n'
  | n' < m = if n < m then [] else [n]
  | otherwise = n : enumDownBy (n' - n) (m - (n' - n)) n'

-- `end` is the last value from which a step stays in the sequence, so no addition overflows.
enumUpBy, enumDownBy :: Int -> Int -> Int -> [Int]
enumUpBy !step !end !n = n : (if n > end then [] else let !n' = n + step in enumUpBy step end n')
enumDownBy !step !end !n = n : (if n < end then [] else let !n' = n + step in enumDownBy step end n')

-- Double ----------------------------------------------------------------------------

instance RealFloat Double where
  isNaN x = x /= x
  isInfinite x = x /= 0.0 && x == x * 2.0
  isNegativeZero x = x == 0.0 && 1.0 / x < 0.0

-- `show` of a Double as GHC writes it: the shortest digits that read back as the same
-- number (floatToDigits of GHC.Float, after Burger and Dybvig), in positional notation
-- for 0.1 <= x < 10^7 and in scientific notation otherwise. The intermediate
-- representation has no conversion from a Double to a string, so this is written here
-- on top of the arithmetic builtins.
prim'showDouble :: Double -> String
prim'showDouble x = showFloating 53 (-1074) x

-- `show` of a Float: the shortest digits that read back as the same binary32 number.
prim'showFloat :: Float -> String
prim'showFloat x = showFloating 24 (-149) (prim'floatToDouble x)

-- `show` of a number of the binary format with p digits in the significand and the least
-- exponent minE of the last digit.
showFloating :: Int -> Int -> Double -> String
showFloating p minE x
  | isNaN x = "NaN"
  | isInfinite x = if x < 0.0 then "-Infinity" else "Infinity"
  | x < 0.0 || isNegativeZero x = '-' : showPosFloating p minE (negate x)
  | otherwise = showPosFloating p minE x

showPosFloating :: Int -> Int -> Double -> String
showPosFloating p minE x =
  let (is, e) = floatToDigits p minE x
      ds = map (\d -> prim'chr (d + 48)) is
  in if e < 0 || e > 7 then showDigitsExp ds e else showDigitsFixed ds e

showDigitsExp :: String -> Int -> String
showDigitsExp ds e = case ds of
  "0" -> "0.0e0"
  [d] -> d : ".0e" ++ prim'showInt (e - 1)
  (d:ds') -> d : '.' : ds' ++ "e" ++ prim'showInt (e - 1)
  [] -> "0.0e0"

showDigitsFixed :: String -> Int -> String
showDigitsFixed ds e
  | e <= 0 = "0." ++ replicate (negate e) '0' ++ ds
  | otherwise = fixedGo e "" ds

fixedGo :: Int -> String -> String -> String
fixedGo 0 s rs = digitsOrZero (reverse s) ++ '.' : digitsOrZero rs
fixedGo n s [] = fixedGo (n - 1) ('0' : s) []
fixedGo n s (r:rs) = fixedGo (n - 1) (r : s) rs

digitsOrZero :: String -> String
digitsOrZero [] = "0"
digitsOrZero ls = ls

-- The mantissa and the exponent of a positive finite number with p digits, as GHC's
-- decodeFloat: x = m * 2^e with low = 2^(p-1) <= m < 2^p. Halving and doubling are exact.
decodeGo :: Double -> Double -> Int -> (Int, Int)
decodeGo low y e
  | y >= low * 2.0 = decodeGo low (y / 2.0) (e + 1)
  | y < low = decodeGo low (y * 2.0) (e - 1)
  | otherwise = (prim'truncDouble y, e)

-- GHC.Float.floatToDigits 10 for x >= 0 in the format of p and minE.
floatToDigits :: Int -> Int -> Double -> ([Int], Int)
floatToDigits p minE x
  | x == 0.0 = ([0], 0)
  | otherwise =
      let low = pow2Int (p - 1)
          (f0, e0) = decodeGo (prim'intToDouble low) x 0
          n = minE - e0
          f = if n > 0 then prim'quotInt f0 (pow2Int n) else f0
          e = if n > 0 then e0 + n else e0
          hidden = f == low
          bf = bnFromInt f
          (r, s, mUp, mDn) =
            if e >= 0 then
              let be = bnPow2 e in
              if hidden
                then (bnMulPow2 (e + 2) bf, bnFromInt 4, bnMulPow2 1 be, be)
                else (bnMulPow2 (e + 1) bf, bnFromInt 2, be, be)
            else if e > minE && hidden
              then (bnMulPow2 2 bf, bnPow2 (negate e + 2), bnFromInt 2, bnFromInt 1)
              else (bnMulPow2 1 bf, bnPow2 (negate e + 1), bnFromInt 1, bnFromInt 1)
          lx = p - 1 + e0
          k1 = prim'quotInt (lx * 8651) 28738
          k0 = if lx >= 0 then k1 + 1 else k1
          k = fdFixup r s mUp k0
          rds = if k >= 0
                  then fdGen [] r (bnMulPow10 k s) mUp mDn
                  else let bk = bnMulPow10 (negate k) (bnFromInt 1)
                       in fdGen [] (bnMul bk r) s (bnMul bk mUp) (bnMul bk mDn)
      in (reverse rds, k)

fdFixup :: [Int] -> [Int] -> [Int] -> Int -> Int
fdFixup r s mUp n
  | n >= 0 = if bnCompare (bnAdd r mUp) (bnMulPow10 n s) /= GT then n else fdFixup r s mUp (n + 1)
  | otherwise = if bnCompare (bnMulPow10 (negate n) (bnAdd r mUp)) s /= GT then n else fdFixup r s mUp (n + 1)

fdGen :: [Int] -> [Int] -> [Int] -> [Int] -> [Int] -> [Int]
fdGen ds rn sN mUpN mDnN =
  let (dn, rn') = bnQuotRemSmall (bnMulSmall 10 rn) sN
      mUpN' = bnMulSmall 10 mUpN
      mDnN' = bnMulSmall 10 mDnN
      low = bnCompare rn' mDnN' == LT
      high = bnCompare (bnAdd rn' mUpN') sN == GT
  in if low && not high then dn : ds
     else if high && not low then dn + 1 : ds
     else if low && high
       then (if bnCompare (bnMulSmall 2 rn') sN == LT then dn : ds else dn + 1 : ds)
       else fdGen (dn : ds) rn' sN mUpN' mDnN'

pow2Int :: Int -> Int
pow2Int n = if n <= 0 then 1 else 2 * pow2Int (n - 1)

-- Natural numbers for floatToDigits: little-endian limbs in base 10000, without
-- high zero limbs.

bnBase :: Int
bnBase = 10000

bnFromInt :: Int -> [Int]
bnFromInt n = if n == 0 then [] else prim'remInt n bnBase : bnFromInt (prim'quotInt n bnBase)

bnNorm :: [Int] -> [Int]
bnNorm xs = reverse (dropWhile (\d -> d == 0) (reverse xs))

bnAdd :: [Int] -> [Int] -> [Int]
bnAdd xs ys = bnAddC 0 xs ys

bnAddC :: Int -> [Int] -> [Int] -> [Int]
bnAddC c [] [] = if c == 0 then [] else [c]
bnAddC c (x:xs) [] = bnAddC1 c x xs []
bnAddC c [] (y:ys) = bnAddC1 c y [] ys
bnAddC c (x:xs) (y:ys) = bnAddC1 c (x + y) xs ys

bnAddC1 :: Int -> Int -> [Int] -> [Int] -> [Int]
bnAddC1 c t xs ys =
  let v = t + c
  in if v >= bnBase then (v - bnBase) : bnAddC 1 xs ys else v : bnAddC 0 xs ys

-- xs - ys for xs >= ys.
bnSub :: [Int] -> [Int] -> [Int]
bnSub xs ys = bnNorm (bnSubB 0 xs ys)

bnSubB :: Int -> [Int] -> [Int] -> [Int]
bnSubB _ [] _ = []
bnSubB b (x:xs) [] = bnSubB1 (x - b) xs []
bnSubB b (x:xs) (y:ys) = bnSubB1 (x - y - b) xs ys

bnSubB1 :: Int -> [Int] -> [Int] -> [Int]
bnSubB1 v xs ys = if v < 0 then (v + bnBase) : bnSubB 1 xs ys else v : bnSubB 0 xs ys

-- k * xs for 0 <= k <= 10000.
bnMulSmall :: Int -> [Int] -> [Int]
bnMulSmall k xs = if k == 0 then [] else bnMulSmallC k 0 xs

bnMulSmallC :: Int -> Int -> [Int] -> [Int]
bnMulSmallC _ c [] = if c == 0 then [] else bnFromInt c
bnMulSmallC k c (x:xs) =
  let v = k * x + c
  in prim'remInt v bnBase : bnMulSmallC k (prim'quotInt v bnBase) xs

bnMul :: [Int] -> [Int] -> [Int]
bnMul [] _ = []
bnMul (x:xs) ys = bnAdd (bnMulSmall x ys) (bnShift (bnMul xs ys))

bnShift :: [Int] -> [Int]
bnShift [] = []
bnShift xs = 0 : xs

bnMulPow2 :: Int -> [Int] -> [Int]
bnMulPow2 n xs
  | n >= 13 = bnMulPow2 (n - 13) (bnMulSmall 8192 xs)
  | otherwise = bnMulSmall (pow2Int n) xs

bnPow2 :: Int -> [Int]
bnPow2 n = bnMulPow2 n (bnFromInt 1)

bnMulPow10 :: Int -> [Int] -> [Int]
bnMulPow10 n xs
  | n >= 4 = bnMulPow10 (n - 4) (bnShift xs)
  | n == 3 = bnMulSmall 1000 xs
  | n == 2 = bnMulSmall 100 xs
  | n == 1 = bnMulSmall 10 xs
  | otherwise = xs

bnCompare :: [Int] -> [Int] -> Ordering
bnCompare xs ys =
  let lx = listLength xs
      ly = listLength ys
  in if lx /= ly then compare lx ly else bnCompareHigh (reverse xs) (reverse ys)

bnCompareHigh :: [Int] -> [Int] -> Ordering
bnCompareHigh (x:xs) (y:ys) = if x == y then bnCompareHigh xs ys else compare x y
bnCompareHigh _ _ = EQ

-- (q, r) with xs = q * ys + r, for a quotient below 10.
bnQuotRemSmall :: [Int] -> [Int] -> (Int, [Int])
bnQuotRemSmall xs ys = bnQuotRemGo 0 xs ys

bnQuotRemGo :: Int -> [Int] -> [Int] -> (Int, [Int])
bnQuotRemGo q xs ys =
  if bnCompare xs ys == LT then (q, xs) else bnQuotRemGo (q + 1) (bnSub xs ys) ys

liftA2 :: Applicative f => (a -> b -> c) -> f a -> f b -> f c
liftA2 f a b = fmap f a <*> b

-- The fields of an unboxed type in a derived instance (ADR 0204). The type of the argument is
-- one of GHC.Exts, which the Prelude cannot name.
prim'showsIntHash, prim'showsWordHash, prim'showsCharHash, prim'showsDoubleHash, prim'showsFloatHash :: a -> ShowS
prim'showsIntHash x s = shows (prim'unsafeCoerce x :: Int) ('#' : s)
prim'showsWordHash x s = shows (prim'unsafeCoerce x :: Word) ('#' : '#' : s)
prim'showsCharHash x s = shows (prim'unsafeCoerce x :: Char) ('#' : s)
prim'showsDoubleHash x s = shows (prim'unsafeCoerce x :: Double) ('#' : '#' : s)
prim'showsFloatHash x s = shows (prim'unsafeCoerce x :: Float) ('#' : s)
