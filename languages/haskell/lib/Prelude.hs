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
infixr 8 ^, ^^, **
infixl 7 *, /, %, :%, `quot`, `rem`, `div`, `mod`
infixl 6 +, -
infixr 6 <>
infixr 5 :, ++, :|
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
-- For `sconcat`. A program sees it only through Data.List.NonEmpty (ADR 0200).
data NonEmpty a = a :| [a]
data Int
-- An exact integer: an immediate when it fits in 63 bits, and a heap value otherwise
-- (ADR 0175).
data Integer
-- Bytes: the decimal digits of an integer, after a '-' for a negative one (ADR 0185), or a
-- primitive literal, which has this type only here (ADR 0181).
data Packed
data Word
data Double
data Float
data Char
newtype IO a = IO (GHC.Prim.State# GHC.Prim.RealWorld -> (# GHC.Prim.State# GHC.Prim.RealWorld, a #))

-- A fraction whose numerator and denominator have no common factor, with a denominator above 0
-- (ADR 0188). In a type of a fixed width, a calculation that overflows may break this, as in GHC.
data Ratio a = !a :% !a
type Rational = Ratio Integer
type String = [Char]
type ShowS = String -> String
type ReadS a = String -> [(a, String)]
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
prim'integerToDecimal :: Integer -> Packed
prim'packedLen :: Packed -> Int
prim'packedByte :: Packed -> Int -> Int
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
-- The bits of a Double as an Int, and back (ADR 0181).
prim'doubleToBits :: Double -> Int
prim'bitsToDouble :: Int -> Double
prim'shiftRInt :: Int -> Int -> Int
prim'eqChar, prim'neChar, prim'ltChar, prim'leChar, prim'gtChar, prim'geChar :: Char -> Char -> Bool
prim'ord :: Char -> Int
prim'chr :: Int -> Char
prim'ioPure :: a -> IO a
prim'ioBind :: IO a -> (a -> IO b) -> IO b
prim'ioThen :: IO a -> IO b -> IO b
prim'putStr :: String -> IO ()
prim'error :: String -> a
prim'raiseDivideByZero, prim'raiseOverflow, prim'raiseUnderflow, prim'raiseRatioZeroDenominator :: a
prim'raiseUserError :: String -> a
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

prim'divZeroError, prim'overflowError, prim'underflowError :: a
prim'divZeroError = prim'raiseDivideByZero
prim'overflowError = prim'raiseOverflow
prim'underflowError = prim'raiseUnderflow

prim'succError, prim'predError :: String -> a
prim'succError ty =
  prim'error ("Enum.succ{" ++ ty ++ "}: tried to take `succ' of maxBound")
prim'predError ty =
  prim'error ("Enum.pred{" ++ ty ++ "}: tried to take `pred' of minBound")

prim'toEnumError :: String -> Int -> String -> a
prim'toEnumError ty n range =
  prim'error
    ( "Enum.toEnum{" ++ ty ++ "}: tag (" ++ prim'showInt n
        ++ ") is outside of bounds " ++ range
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
-- `putStrLn` uses it, so a last alternative for all values keeps the exception of a failed
-- match out of small programs (ADR 0190).
(++) list ys = case list of
  x : xs -> x : (xs ++ ys)
  _ -> ys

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
listFoldl' f z ls = prim'seq z (foldlForced f z ls)

-- listFoldl' for a value z that is evaluated already.
foldlForced :: (b -> a -> b) -> b -> [a] -> b
foldlForced _ z [] = z
foldlForced f z (x:xs) = let z' = f z x in prim'seq z' (foldlForced f z' xs)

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
  -- The forms of GHC, which decide the comparisons with a NaN inside a value (ADR 0181).
  x < y = not (y <= x)
  x <= y = case compare x y of { GT -> False; _ -> True }
  x > y = not (x <= y)
  x >= y = y <= x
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
  recip :: a -> a
  recip x = 1 / x
  x / y = x * recip y
  fromRational :: Rational -> a
  -- The number that realToFrac converts, and the number that readFloat has scanned as
  -- prim'readUnsigned gives it (ADR 0188).
  prim'fromReal :: Prim'Real -> a
  prim'fromReal (Prim'D x) = fromRational (toRational x)
  prim'fromReal (Prim'R x) = fromRational x
  prim'fromWritten :: String -> Int -> Int -> Int -> Int -> a
  prim'fromWritten s m n e k = fromRational (prim'writtenRational s m n e k)

class (Num a, Ord a) => Integral a where
  quot, rem, div, mod :: a -> a -> a
  quotRem, divMod :: a -> a -> (a, a)
  toInteger :: a -> Integer
  quotRem x y = (quot x y, rem x y)
  divMod x y = (div x y, mod x y)
  -- The calculations of Ratio (ADR 0188). These are the ones of GHC, which give its values when
  -- they overflow. The first argument of prim'ratioAdd is True for a subtraction.
  prim'gcd :: a -> a -> a
  prim'ratioAdd :: Bool -> Ratio a -> Ratio a -> Ratio a
  prim'ratioMul, prim'ratioDiv :: Ratio a -> Ratio a -> Ratio a
  prim'ratioLess :: Ratio a -> Ratio a -> Bool
  prim'ratioRound, prim'ratioFloor, prim'ratioCeiling :: Integral b => Ratio a -> b
  prim'gcd x y = if y == 0 then abs x else prim'gcd y (x `rem` y)
  prim'ratioAdd minus (x :% y) (x' :% y') =
    prim'reduce (if minus then x * y' - x' * y else x * y' + x' * y) (y * y')
  prim'ratioMul (x :% y) (x' :% y') = prim'reduce (x * x') (y * y')
  prim'ratioDiv (x :% y) (x' :% y') = (x * y') % (y * x')
  prim'ratioLess (x :% y) (x' :% y') = x * y' < x' * y
  prim'ratioRound r = case properFraction r of
    (n, f) ->
      let away = if r < 0 then n - 1 else n + 1
      in case compare (abs f) (1 :% 2) of
           LT -> n
           EQ -> if odd n then away else n
           GT -> away
  prim'ratioFloor r = case properFraction r of (n, f) -> if f < 0 then n - 1 else n
  prim'ratioCeiling r = case properFraction r of (n, f) -> if f > 0 then n + 1 else n

class (Num a, Ord a) => Real a where
  toRational :: a -> Rational
  prim'toReal :: a -> Prim'Real
  prim'toReal x = Prim'R (toRational x)

-- A number on its way through realToFrac, which keeps a NaN, an infinity, and -0.0 (ADR 0188).
data Prim'Real = Prim'D !Double | Prim'R Rational

class (Real a, Fractional a) => RealFrac a where
  properFraction :: Integral b => a -> (b, a)
  truncate, round, ceiling, floor :: Integral b => a -> b
  truncate x = fst (properFraction x)
  round x = case properFraction x of
    (n, r) ->
      let away = if r < 0 then n - 1 else n + 1
          side = signum (abs r - 0.5)
      in if side == -1 then n
         else if side == 0 then (if even n then n else away)
         else if side == 1 then away
         else error "round default defn: Bad value"
  ceiling x = case properFraction x of (n, r) -> if r > 0 then n + 1 else n
  floor x = case properFraction x of (n, r) -> if r < 0 then n - 1 else n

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
  log1p, expm1, log1pexp, log1mexp :: a -> a
  log1p x = log (1.0 + x)
  expm1 x = exp x - 1.0
  log1pexp x = log1p (exp x)
  log1mexp x = log1p (negate (exp x))

class (RealFrac a, Floating a) => RealFloat a where
  floatRadix :: a -> Integer
  floatDigits :: a -> Int
  floatRange :: a -> (Int, Int)
  decodeFloat :: a -> (Integer, Int)
  encodeFloat :: Integer -> Int -> a
  exponent :: a -> Int
  significand :: a -> a
  scaleFloat :: Int -> a -> a
  isNaN, isInfinite, isDenormalized, isNegativeZero, isIEEE :: a -> Bool
  atan2 :: a -> a -> a
  exponent x = case decodeFloat x of (m, e) -> if m == 0 then 0 else e + floatDigits x
  significand x = case decodeFloat x of (m, _) -> encodeFloat m (negate (floatDigits x))
  scaleFloat k x
    | k == 0 || x == 0 || isNaN x || isInfinite x = x
    | otherwise = case decodeFloat x of
        (m, e) -> case floatRange x of
          (low, high) ->
            let !b = high - low + 4 * floatDigits x
            in encodeFloat m (e + max (negate b) (min b k))
  atan2 = prim'atan2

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
  ('[':rest) -> case dropWhile isSpaceChar rest of
    ']':rs -> [([], rs)]
    str -> readElems r str
  _ -> []
  where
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
  liftA2 :: (a -> b -> c) -> f a -> f b -> f c
  (<*>) = liftA2 id
  a *> b = fmap (const id) a <*> b
  (<*) = liftA2 const
  liftA2 f a b = fmap f a <*> b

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
  sconcat :: NonEmpty a -> a
  stimes :: Integral b => b -> a -> a
  a <> b = sconcat (a :| [b])
  sconcat (a :| as) = go a as
    where
      go b (c:cs) = b <> go c cs
      go b [] = b
  stimes n x
    | n <= 0 = error "stimes: positive multiplier expected"
    | otherwise = stimesPositive n x

class Semigroup a => Monoid a where
  mempty :: a
  mappend :: a -> a -> a
  mconcat :: [a] -> a
  mappend = (<>)
  mconcat xs = listFoldr mappend mempty xs

class Foldable t where
  fold :: Monoid m => t m -> m
  foldMap :: Monoid m => (a -> m) -> t a -> m
  foldMap' :: Monoid m => (a -> m) -> t a -> m
  foldr :: (a -> b -> b) -> b -> t a -> b
  foldr' :: (a -> b -> b) -> b -> t a -> b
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
  foldMap' f = foldl' (\acc x -> acc <> f x) mempty
  foldr f z t = listFoldr f z (foldMap (\x -> [x]) t)
  foldr' f z0 xs = foldl (\k x z -> prim'seq z (k (f x z))) id xs z0
  foldl f z t = listFoldl f z (foldMap (\x -> [x]) t)
  foldl' f z0 xs = prim'seq z0 (foldr (\x k z -> let z' = f z x in prim'seq z' (k z')) id xs z0)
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
  prim'gcd = prim'gcdInt

instance Real Int where
  -- A Double holds these numbers exactly.
  prim'toReal x
    | x > 9007199254740992 = Prim'R (toRational x)
    | x < -9007199254740992 = Prim'R (toRational x)
    | otherwise = Prim'D (prim'intToDouble x)
  toRational x = prim'intToInteger x :% 1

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
  succ x = if x == maxBound then prim'error "Prelude.Enum.succ{Int}: tried to take `succ' of maxBound" else x + 1
  pred x = if x == minBound then prim'error "Prelude.Enum.pred{Int}: tried to take `pred' of minBound" else x - 1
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
  prim'gcd = prim'gcdInteger
  prim'ratioAdd = prim'addRational
  prim'ratioMul = prim'mulRational
  prim'ratioDiv a (x :% y)
    | x == 0 = prim'ratioZeroError
    | x < 0 = prim'mulRational a (negate y :% negate x)
    | otherwise = prim'mulRational a (y :% x)
  prim'ratioLess (x :% y) (x' :% y')
    | y == y' = x < x'
    | x < 0 = x' >= 0 || x * y' < x' * y
    | otherwise = x' > 0 && x * y' < x' * y
  prim'ratioRound (x :% y) = fromInteger (case divMod x y of
    (q, r) -> case compare (r + r) y of
      LT -> q
      EQ -> if even q then q else q + 1
      GT -> q + 1)
  prim'ratioFloor (x :% y) = fromInteger (div x y)
  prim'ratioCeiling (x :% y) = fromInteger (negate (div (negate x) y))

-- Two immediates divide as Ints.
prim'gcdInteger :: Integer -> Integer -> Integer
prim'gcdInteger !a !b
  | prim'integerIsSmall a && prim'integerIsSmall b =
      prim'intToInteger (prim'gcdInt (prim'integerSmallVal a) (prim'integerSmallVal b))
  | b == 0 = abs a
  | otherwise = prim'gcdInteger b (prim'remInteger a b)

prim'gcdInt :: Int -> Int -> Int
prim'gcdInt !a !b = if b == 0 then abs a else prim'gcdInt b (prim'remInt a b)

-- The sum or the difference by Knuth (4.5.1), whose products and divisions are smaller than those
-- of GHC (ADR 0188).
prim'addRational :: Bool -> Rational -> Rational -> Rational
prim'addRational minus (x :% y) (x' :% y') =
  prim'sumRational x y (if minus then negate x' else x') y'

prim'sumRational :: Integer -> Integer -> Integer -> Integer -> Rational
prim'sumRational !x !y !x' !y'
  | y == 1 = (x * y' + x') :% y'
  | y' == 1 = (x + x' * y) :% y
  | otherwise =
      let !d = prim'gcdInteger y y'
      in if d == 1 then (x * y' + x' * y) :% (y * y')
         else
           let !part = quot y d
           in let !t = x * quot y' d + x' * part
           in let !g = prim'gcdInteger t d
           in if g == 1 then t :% (part * y') else quot t g :% (part * quot y' g)

prim'mulRational :: Rational -> Rational -> Rational
prim'mulRational (x :% y) (x' :% y') =
  let !d = if y' == 1 then 1 else prim'gcdInteger x y'
      !e = if y == 1 then 1 else prim'gcdInteger x' y
  in (prim'over x d * prim'over x' e) :% (prim'over y e * prim'over y' d)

prim'over :: Integer -> Integer -> Integer
prim'over !x !d = if d == 1 then x else quot x d

instance Real Integer where
  toRational x = x :% 1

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
      !s -> decimalChars s (prim'packedLen s - 1) ""

-- The characters at 0 .. i before the string.
decimalChars :: Packed -> Int -> String -> String
decimalChars !s !i acc
  | i < 0 = acc
  | otherwise = let !c = prim'chr (prim'packedByte s i) in decimalChars s (i - 1) (c : acc)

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
  | otherwise = case leadingBits n of (m, e) -> prim'scaleExact e (prim'intToDouble m)

prim'integerToFloat :: Integer -> Float
prim'integerToFloat n
  | prim'integerIsSmall n = prim'intToFloat (prim'integerSmallVal n)
  | n < 0 = negate (prim'integerToFloat (negate n))
  | otherwise = case leadingBits n of
      (m, e) -> prim'doubleToFloat (prim'scaleExact e (prim'floatToDouble (prim'intToFloat m)))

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
  toRational x = toInteger x :% 1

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
  signum x = if x > 0.0 then 1.0 else if x < 0.0 then -1.0 else x
  fromInteger = prim'integerToDouble

instance Fractional Double where
  (/) = prim'divDouble
  fromRational = prim'ratioToDouble
  prim'fromReal (Prim'D x) = x
  prim'fromReal (Prim'R x) = prim'ratioToDouble x
  prim'fromWritten = prim'writtenFloating 53 (-1074)

instance Real Double where
  toRational = prim'doubleToRatio 1024
  prim'toReal x = Prim'D x

instance RealFrac Double where
  properFraction = prim'splitWhole 1024
  truncate x = fromInteger (prim'truncated 1024 x)
  round x = fromInteger (prim'rounded 1024 x)
  floor x = fromInteger (prim'floored 1024 x)
  ceiling x = fromInteger (prim'ceiled 1024 x)

instance Floating Double where
  pi = 3.141592653589793
  sqrt = prim'sqrtDouble
  exp = prim'exp
  log = prim'log
  (**) = prim'power
  sin = prim'sin
  cos = prim'cos
  tan = prim'tan
  asin = prim'asin
  acos = prim'acos
  atan = prim'atan
  sinh = prim'sinh
  cosh = prim'cosh
  tanh = prim'tanh
  asinh = prim'asinh
  acosh = prim'acosh
  atanh = prim'atanh
  log1p = prim'log1p
  expm1 = prim'expm1
  log1pexp = prim'log1pexp
  log1mexp = prim'log1mexp

-- The forms of GHC.Float.
prim'log1pexp, prim'log1mexp :: (Ord a, Floating a) => a -> a
prim'log1pexp a
  | a <= 18 = log1p (exp a)
  | a <= 100 = a + exp (negate a)
  | otherwise = a
prim'log1mexp a
  | a > negate (log 2) = log (negate (expm1 a))
  | otherwise = log1p (negate (exp a))

instance Read Double where
  readsPrec _ s = prim'readFloating 53 (-1074) s

-- The number at the start of the string, in the format with p digits and the least exponent
-- minE of the last digit, and the rest. It has the form of readWritten.
prim'readFloating :: Int -> Int -> String -> [(Double, String)]
prim'readFloating p minE s = case dropWhile isSpaceChar s of
  '(':cs ->
    [ (x, rest)
    | (x, more) <- prim'readFloating p minE cs, ')':rest <- [dropWhile isSpaceChar more]
    ]
  '-':cs -> [(negate x, rest) | (x, rest) <- positive (dropWhile isSpaceChar cs)]
  cs -> positive cs
  where
    positive t = case t of
      'N':'a':'N':rest | endsName rest -> [(prim'nan, rest)]
      'I':'n':'f':'i':'n':'i':'t':'y':rest | endsName rest -> [(prim'infinity, rest)]
      _ -> prim'readUnsigned
        (\n -> prim'nearestScaled p minE n 0) (prim'writtenFloating p minE) t
    endsName (c:_) = not
      (isDecDigit c || c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c == '_' || c == '\''
        || prim'ord c > 160)
    endsName [] = True

-- The number at the start of s and the rest: `whole n` for the digits of a radix with the value n,
-- and otherwise `value s m n e k`, which is the n digits at the start of s, whose value is m if n is
-- small, times 10^k. A point stands among the digits when e, the exponent without the written one,
-- is negative.
prim'readUnsigned
  :: (Integer -> a) -> (String -> Int -> Int -> Int -> Int -> a) -> String -> [(a, String)]
prim'readUnsigned whole value s = case s of
  '0':c:cs
    | c == 'x' || c == 'X' -> inRadix 16 c cs
    | c == 'o' || c == 'O' -> inRadix 8 c cs
    | c == 'b' || c == 'B' -> inRadix 2 c cs
  _ -> case prim'scanDigits s 0 0 of
    (# m, n, rest #)
      | n == 0 -> []
      | '.':more@(d:_) <- rest, isDecDigit d -> case prim'scanDigits more m n of
          (# m', n', end #) -> prim'readExponent (value s m' n' (n - n')) (n - n') end
      | otherwise -> prim'readExponent (value s m n 0) 0 rest
  where
    inRadix radix c cs =
      [ (whole (digitsToInteger r ds), rest)
      | (WrittenInt _ r ds, rest) <- readRadix False radix c cs
      ]

-- The digits at the start of the string behind the n digits with the value m, and the rest. The
-- value is right up to 18 digits.
prim'scanDigits :: String -> Int -> Int -> (# Int, Int, String #)
prim'scanDigits s !m !n = case s of
  c:cs | isDecDigit c -> prim'scanDigits cs (m * 10 + (prim'ord c - 48)) (n + 1)
  _ -> (# m, n, s #)

-- The value at the exponent e and the one that may follow in the string end.
prim'readExponent :: (Int -> a) -> Int -> String -> [(a, String)]
prim'readExponent value !e end = case end of
  c:rest | (c == 'e' || c == 'E') && startsExponent rest -> case rest of
    '-':cs -> scaled (negate 1) cs
    '+':cs -> scaled 1 cs
    _ -> scaled 1 rest
  _ -> [(value e, end)]
  where
    scaled sign cs = case span isDecDigit cs of
      (es, rest) -> [(value (e + sign * listFoldl' bounded 0 es), rest)]
    -- An exponent of 2^50 is as good as a greater one.
    bounded !acc d = if acc > 1125899906842624 then acc else acc * 10 + digitOf d

-- The value of prim'readUnsigned in the format with p digits and the least exponent minE. One
-- operation on Doubles is enough when it has exact operands. A Double holds digits up to 2^53 and
-- 10^22 exactly. For a Float the result is rounded a second time, which changes nothing when the
-- operands are exact in 24 bits, since 53 >= 2 * 24 + 2: digits up to 2^24, and 10^10. The result
-- is then no subnormal number.
prim'writtenFloating :: Int -> Int -> String -> Int -> Int -> Int -> Int -> Double
prim'writtenFloating !p !minE s !m !n !e !k
  | n <= 18 && m <= (if p == 53 then 9007199254740992 else 16777216) && k <= most && k >= negate most =
      if k >= 0 then prim'intToDouble m * prim'tenTo k 1.0
      else prim'intToDouble m / prim'tenTo (negate k) 1.0
  | n <= 18 =
      if m == 0 || k < -420 then 0.0
      else if k > 400 then prim'infinity
      else prim'nearestDecimal p minE (prim'intToInteger m) k
  | otherwise = prim'decimalValue p minE (prim'writtenDigits s n e) k
  where most = if p == 53 then 22 else 10

-- The exact value of prim'readUnsigned.
prim'writtenRational :: String -> Int -> Int -> Int -> Int -> Rational
prim'writtenRational s !m !n !e !k
  | digits == 0 = 0 :% 1
  | k >= 0 = (digits * 10 ^ k) :% 1
  | otherwise = digits % (10 ^ negate k)
  where
    !digits =
      if n <= 18 then prim'intToInteger m else digitsToInteger 10 (prim'writtenDigits s n e)

prim'writtenDigits :: String -> Int -> Int -> String
prim'writtenDigits s n e = [c | c <- take (if e < 0 then n + 1 else n) s, isDecDigit c]

-- The number nearest to the digits ds times 10^e, rounded once. A number halfway between two of
-- the format has at most 767 digits, so of more than 800 digits only whether the rest is 0
-- counts.
prim'decimalValue :: Int -> Int -> String -> Int -> Double
prim'decimalValue p minE ds !e
  | n == 0 || n + e < -400 = 0.0
  | n + e > 400 = prim'infinity
  | n > 800 = case splitAt 800 digits of
      (first, rest) ->
        if all (== '0') rest then value first (e + n - 800)
        else value (first ++ "1") (e + n - 801)
  | otherwise = value digits e
  where
    digits = dropWhile (== '0') ds
    !n = listLength digits
    value written = prim'nearestDecimal p minE (digitsToInteger 10 written)

-- The number nearest to m * 10^k, for a positive m.
prim'nearestDecimal :: Int -> Int -> Integer -> Int -> Double
prim'nearestDecimal p minE !m !k
  | k >= 0 = prim'nearestScaled p minE (m * 10 ^ k) 0
  | otherwise = prim'nearestRatio p minE m (10 ^ negate k)

-- 10^k * x for 0 <= k.
prim'tenTo :: Int -> Double -> Double
prim'tenTo !k !x = if k == 0 then x else prim'tenTo (k - 1) (x * 10.0)

instance Enum Double where
  succ x = x + 1.0
  pred x = x - 1.0
  toEnum = prim'intToDouble
  fromEnum = prim'lowBits
  enumFrom = prim'enumFrom
  enumFromThen = prim'enumFromThen
  enumFromTo = prim'enumFromTo
  enumFromThenTo = prim'enumFromThenTo

-- The low 64 bits of the integer part, and 0 for an infinity and a NaN.
prim'lowBits :: Double -> Int
prim'lowBits !x
  | prim'absDouble x < 9.223372036854775808e18 = prim'truncDouble x
  | otherwise = case prim'splitDouble (prim'absDouble x) of
      (# m, e #) ->
        let !n = if e > 63 then 0 else prim'shiftLInt m e
        in if x < 0.0 then negate n else n

-- The enumerations of GHC.Real: each number is found from the first one.
prim'enumFrom :: Fractional a => a -> [a]
prim'enumFrom n = go 0
  where go !k = let !x = n + k in x : go (k + 1)

prim'enumFromThen :: Fractional a => a -> a -> [a]
prim'enumFromThen n m = go 0
  where
    !step = m - n
    go !k = let !x = n + k * step in x : go (k + 1)

prim'enumFromTo :: (Ord a, Fractional a) => a -> a -> [a]
prim'enumFromTo n m = let !to = m + 1 / 2 in takeWhile (<= to) (prim'enumFrom n)

prim'enumFromThenTo :: (Ord a, Fractional a) => a -> a -> a -> [a]
prim'enumFromThenTo a b c =
  let !half = (b - a) / 2
      !end = c + half
  in takeWhile (if b >= a then (<= end) else (>= end)) (prim'enumFromThen a b)

instance RealFloat Double where
  floatRadix _ = 2
  floatDigits _ = 53
  floatRange _ = (-1021, 1024)
  decodeFloat = prim'decodeDouble
  encodeFloat m e = case prim'leadingDouble m of
    (# x, k #) -> prim'scaleRounded 53 (-1074) x (k + prim'clampExponent e)
  isNaN x = x /= x
  isInfinite x = x == prim'infinity || x == negate prim'infinity
  isDenormalized x = x /= 0.0 && prim'exponentField x == 0
  isNegativeZero x = prim'doubleToBits x == minBound
  isIEEE _ = True

-- (m, e) with x = m * 2^e, where m has 53 bits unless it is 0. An infinity and a NaN give what
-- GHC reads in their bits.
prim'decodeDouble :: Double -> (Integer, Int)
prim'decodeDouble !x
  | x == 0.0 = (0, 0)
  | x /= x = (6755399441055744, 972)
  | otherwise = case prim'splitDouble (prim'absDouble x) of
      (# m, e #) ->
        let !k = 53 - prim'intBits m
            !n = prim'intToInteger (prim'shiftLInt m k)
        in (if x < 0.0 then negate n else n, e - k)

-- (x, k) with m near x * 2^k: the nearest Double when m is an Int, and the first 53 bits of m
-- otherwise, as GHC does.
prim'leadingDouble :: Integer -> (# Double, Int #)
prim'leadingDouble !m
  | m >= -9223372036854775808 && m <= 9223372036854775807 =
      (# prim'intToDouble (prim'integerToIntWrap m), 0 #)
  | m < 0 = case prim'leadingDouble (negate m) of (# x, k #) -> (# negate x, k #)
  | otherwise =
      let !k = prim'integerBits m - 53
      in (# prim'intToDouble (prim'integerToIntWrap (prim'shiftRInteger m k)), k #)

prim'clampExponent :: Int -> Int
prim'clampExponent e = max (-1099511627776) (min 1099511627776 e)

-- x * 2^k in the format of p and minE, rounded once.
prim'scaleRounded :: Int -> Int -> Double -> Int -> Double
prim'scaleRounded p minE !x !k
  | x == 0.0 = x
  | otherwise = case prim'splitDouble (prim'absDouble x) of
      (# m, e #) ->
        let !y = prim'nearestMagnitude p minE (prim'intToInteger m) (e + k)
        in if x < 0.0 then negate y else y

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
  fromRational = prim'ratioToFloat
  prim'fromReal (Prim'D x) = prim'doubleToFloat x
  prim'fromReal (Prim'R x) = prim'ratioToFloat x
  prim'fromWritten s m n e k = prim'doubleToFloat (prim'writtenFloating 24 (-149) s m n e k)

instance Real Float where
  toRational x = prim'doubleToRatio 128 (prim'floatToDouble x)
  prim'toReal x = Prim'D (prim'floatToDouble x)

instance RealFrac Float where
  properFraction x = case prim'splitWhole 128 (prim'floatToDouble x) of
    (n, r) -> (n, prim'doubleToFloat r)
  truncate x = fromInteger (prim'truncated 128 (prim'floatToDouble x))
  round x = fromInteger (prim'rounded 128 (prim'floatToDouble x))
  floor x = fromInteger (prim'floored 128 (prim'floatToDouble x))
  ceiling x = fromInteger (prim'ceiled 128 (prim'floatToDouble x))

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
  log1p = prim'viaDouble log1p
  expm1 = prim'viaDouble expm1
  log1pexp = prim'log1pexp
  log1mexp = prim'log1mexp

instance RealFloat Float where
  floatRadix _ = 2
  floatDigits _ = 24
  floatRange _ = (-125, 128)
  -- A Float has 24 digits as a Double too, so the others are 0.
  decodeFloat x = case prim'decodeDouble (prim'floatToDouble x) of
    (m, e) ->
      if e == 972 then (prim'shiftRInteger m 29, 105)
      else if m == 0 then (0, 0) else (prim'shiftRInteger m 29, e + 29)
  encodeFloat m e = case prim'leadingDouble m of
    (# x, k #) -> prim'doubleToFloat
      (prim'scaleRounded 24 (-149) (prim'floatToDouble (prim'doubleToFloat x)) (k + prim'clampExponent e))
  isIEEE _ = True
  isDenormalized x =
    let !y = prim'absDouble (prim'floatToDouble x) in y > 0.0 && y < 1.1754943508222875e-38
  isNaN x = isNaN (prim'floatToDouble x)
  isInfinite x = isInfinite (prim'floatToDouble x)
  isNegativeZero x = isNegativeZero (prim'floatToDouble x)

instance Read Float where
  readsPrec _ s = [(prim'doubleToFloat x, rest) | (x, rest) <- prim'readFloating 24 (-149) s]

instance Enum Float where
  succ x = x + 1.0
  pred x = x - 1.0
  toEnum = prim'intToFloat
  fromEnum x = prim'lowBits (prim'floatToDouble x)
  enumFrom = prim'enumFrom
  enumFromThen = prim'enumFromThen
  enumFromTo = prim'enumFromTo
  enumFromThenTo = prim'enumFromThenTo

instance Show Float where
  showsPrec d x
    | x < 0.0 || isNegativeZero x = showParen (d > 6) (showString (prim'showFloat x))
    | otherwise = showString (prim'showFloat x)

-- Ratio (ADR 0188) ----------------------------------------------------------------

prim'ratioZeroError :: a
prim'ratioZeroError = prim'raiseRatioZeroDenominator

-- The fraction of a numerator and a denominator that is not negative.
prim'reduce :: Integral a => a -> a -> Ratio a
prim'reduce !x !y
  | y == 0 = prim'ratioZeroError
  | otherwise = let !d = prim'gcd x y in quot x d :% quot y d

(%) :: Integral a => a -> a -> Ratio a
x % y = prim'reduce (x * signum y) (abs y)

numerator, denominator :: Ratio a -> a
numerator (x :% _) = x
denominator (_ :% y) = y

-- The simplest fraction between x - eps and x + eps, as GHC finds it.
approxRational :: RealFrac a => a -> a -> Rational
approxRational x eps =
  prim'simplest (toRational x - toRational eps) (toRational x + toRational eps)

prim'simplest :: Rational -> Rational -> Rational
prim'simplest x y
  | y < x = prim'simplest y x
  | x == y = x
  | x > 0 = prim'simplestPositive (numerator x) (denominator x) (numerator y) (denominator y)
  | y < 0 =
      negate
        (prim'simplestPositive
          (negate (numerator y)) (denominator y) (negate (numerator x)) (denominator x))
  | otherwise = 0 :% 1

prim'simplestPositive :: Integer -> Integer -> Integer -> Integer -> Rational
prim'simplestPositive n d n' d' = case (quotRem n d, quotRem n' d') of
  ((q, r), (q', r'))
    | r == 0 -> q :% 1
    | q /= q' -> (q + 1) :% 1
    | otherwise -> case prim'simplestPositive d' r' d r of
        n'' :% d'' -> (q * n'' + d'') :% n''

prim'eqRational :: Rational -> Rational -> Bool
prim'eqRational (x :% y) (x' :% y') = x == x' && y == y'

prim'negRational :: Rational -> Rational
prim'negRational (x :% y) = negate x :% y

instance Eq a => Eq (Ratio a) where
  (x :% y) == (x' :% y') = x == x' && y == y'

instance Integral a => Ord (Ratio a) where
  compare p@(x :% y) q@(x' :% y')
    | x == x' && y == y' = EQ
    | prim'ratioLess q p = GT
    | otherwise = LT
  (<) = prim'ratioLess
  x <= y = not (prim'ratioLess y x)
  x > y = prim'ratioLess y x
  x >= y = not (prim'ratioLess x y)

instance Integral a => Num (Ratio a) where
  (+) = prim'ratioAdd False
  (-) = prim'ratioAdd True
  (*) = prim'ratioMul
  negate (x :% y) = negate x :% y
  abs (x :% y) = abs x :% y
  signum (x :% _) = signum x :% 1
  fromInteger n = fromInteger n :% 1

instance Integral a => Fractional (Ratio a) where
  (/) = prim'ratioDiv
  recip (x :% y)
    | x == 0 = prim'ratioZeroError
    | x < 0 = negate y :% negate x
    | otherwise = y :% x
  fromRational (x :% y) = fromInteger x % fromInteger y

instance Integral a => Real (Ratio a) where
  toRational (x :% y) = toInteger x :% toInteger y

instance Integral a => RealFrac (Ratio a) where
  properFraction (x :% y) = case quotRem x y of (q, r) -> (fromInteger (toInteger q), r :% y)
  truncate (x :% y) = fromInteger (toInteger (quot x y))
  round = prim'ratioRound
  floor = prim'ratioFloor
  ceiling = prim'ratioCeiling

instance Integral a => Enum (Ratio a) where
  succ x = x + 1
  pred x = x - 1
  toEnum n = fromInteger (prim'intToInteger n) :% 1
  fromEnum = truncate
  enumFrom = prim'enumFrom
  enumFromThen = prim'enumFromThen
  enumFromTo = prim'enumFromTo
  enumFromThenTo = prim'enumFromThenTo

instance Show a => Show (Ratio a) where
  showsPrec d (x :% y) =
    showParen (d > 7) (showsPrec 8 x . showString " % " . showsPrec 8 y)

instance (Integral a, Read a) => Read (Ratio a) where
  readsPrec d s = prim'readRatio (d > 7) (dropWhile isSpaceChar s)

-- A fraction in parentheses, or one without them unless they are needed.
prim'readRatio :: (Integral a, Read a) => Bool -> String -> [(Ratio a, String)]
prim'readRatio needed s = (if needed then [] else bare) ++ inside
  where
    bare =
      [ (x % y, rest)
      | (x, more) <- readsPrec 8 s
      , '%':after <- [dropWhile isSpaceChar more]
      , not (startsSymbol after)
      , (y, rest) <- readsPrec 8 after
      ]
    inside = case s of
      '(':cs ->
        [ (x, rest)
        | (x, more) <- prim'readRatio False (dropWhile isSpaceChar cs)
        , ')':rest <- [dropWhile isSpaceChar more]
        ]
      _ -> []
    startsSymbol (c:_) = c `elem` "!@#$%&*+./<=>?\\^|:-~"
    startsSymbol [] = False

-- The integer that an x of at least 2^62, an infinity, or a NaN gives in GHC: x itself, and
-- 2^top and 3 * 2^(top - 1), whose low 64 bits are 0.
prim'wholeToInteger :: Int -> Double -> Integer
prim'wholeToInteger !top !x
  | x - x == 0.0 = case prim'splitDouble (prim'absDouble x) of
      (# m, e #) -> signed (prim'shiftLInteger (prim'intToInteger m) e)
  | x == x = signed (prim'shiftLInteger 1 top)
  | otherwise = prim'shiftLInteger 3 (top - 1)
  where signed n = if x < 0.0 then negate n else n

-- Whether the integer part of x is an immediate.
prim'isNear :: Double -> Bool
prim'isNear !x = x > -4.611686018427387904e18 && x < 4.611686018427387904e18

prim'truncated, prim'rounded, prim'floored, prim'ceiled :: Int -> Double -> Integer
prim'truncated top !x
  | prim'isNear x = prim'intToInteger (prim'truncDouble x)
  | otherwise = prim'wholeToInteger top x
prim'rounded top !x
  | prim'isNear x = prim'intToInteger (prim'roundDouble x)
  | otherwise = prim'wholeToInteger top x
prim'floored top !x
  | prim'isNear x = prim'intToInteger (prim'floorInt x)
  | otherwise = prim'wholeToInteger top x
prim'ceiled top !x
  | prim'isNear x =
      let !n = prim'truncDouble x
      in prim'intToInteger (if prim'intToDouble n < x then n + 1 else n)
  | otherwise = prim'wholeToInteger top x

-- Rounds to the nearest integer, and to the even one at a half.
prim'roundDouble :: Double -> Int
prim'roundDouble !x =
  let !n = prim'truncDouble x
  in let !r = prim'absDouble (x - prim'intToDouble n)
  in if r < 0.5 || (r == 0.5 && prim'andInt n 1 == 0) then n
     else if x < 0.0 then n - 1 else n + 1

prim'splitWhole :: Num b => Int -> Double -> (b, Double)
prim'splitWhole top !x
  | prim'isNear x =
      let !n = prim'truncDouble x
          !whole = prim'intToDouble n
          !r = if x == whole then 0.0 else x - whole
      in (fromInteger (prim'intToInteger n), r)
  | otherwise = (fromInteger (prim'wholeToInteger top x), 0.0)

prim'doubleToRatio :: Int -> Double -> Rational
prim'doubleToRatio top !x
  | x == 0.0 = 0 :% 1
  | x - x == 0.0 = case prim'splitOdd (prim'absDouble x) of
      (# m, e #) ->
        let !n = prim'intToInteger (if x < 0.0 then negate m else m)
        in if e >= 0 then prim'shiftLInteger n e :% 1 else n :% prim'shiftLInteger 1 (negate e)
  | otherwise = prim'wholeToInteger top x :% 1

-- The nearest number to a fraction. The division of two exact Doubles rounds once. For a Float the
-- result is rounded a second time, which changes nothing when the operands are exact in 24 bits.
prim'ratioToDouble :: Rational -> Double
prim'ratioToDouble (n :% d)
  | d == 1 = prim'integerToDouble n
  | prim'isExact 9007199254740992 n && prim'isExact 9007199254740992 d =
      prim'intToDouble (prim'integerSmallVal n) / prim'intToDouble (prim'integerSmallVal d)
  | otherwise = prim'nearestFraction 53 (-1074) n d

prim'ratioToFloat :: Rational -> Float
prim'ratioToFloat (n :% d)
  | d == 1 = prim'integerToFloat n
  | prim'isExact 16777216 n && prim'isExact 16777216 d = prim'doubleToFloat
      (prim'intToDouble (prim'integerSmallVal n) / prim'intToDouble (prim'integerSmallVal d))
  | otherwise = prim'doubleToFloat (prim'nearestFraction 24 (-149) n d)

prim'isExact :: Int -> Integer -> Bool
prim'isExact !most !n =
  prim'integerIsSmall n
    && (let !k = prim'integerSmallVal n in k <= most && k >= negate most)

-- The sign of a fraction stays on a 0.
prim'nearestFraction :: Int -> Int -> Integer -> Integer -> Double
prim'nearestFraction p minE !n !d
  | n < 0 = negate (prim'nearestRatio p minE (negate n) d)
  | otherwise = prim'nearestRatio p minE n d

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
  showsPrec _ '\'' s = showString "'\\''" s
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

-- `<` of a tuple and of a derived type with at most three constructors, as GHC derives it.
prim'isLess :: Ordering -> Bool
prim'isLess LT = True
prim'isLess _ = False

-- x < y for values that start with fields that compare as o, and the rest of the fields.
prim'lessThen :: Ordering -> Bool -> Bool
prim'lessThen o rest = case o of { LT -> True; EQ -> rest; GT -> False }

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
  stimes n x = case compare n 0 of
    LT -> error "stimes: Ordering, negative multiplier"
    EQ -> EQ
    GT -> x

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

instance Semigroup () where
  _ <> _ = ()

instance Monoid () where
  mempty = ()
  mconcat _ = ()

instance Bounded () where
  minBound = ()
  maxBound = ()

instance Show () where
  showsPrec _ u = u `seq` showString "()"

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
  stimes n x
    | n < 0 = error "stimes: [], negative multiplier"
    | otherwise = rep n
    where
      rep i = if i == 0 then [] else x ++ rep (i - 1)

instance Monoid [a] where
  mempty = []
  mconcat = listFoldr (++) []

instance Functor [] where
  fmap = map

instance Applicative [] where
  pure x = [x]
  fs <*> xs = listConcatMap (\f -> map f xs) fs
  liftA2 f xs ys = listConcatMap (\x -> map (f x) ys) xs
  xs *> ys = listConcatMap (\_ -> ys) xs

instance Monad [] where
  xs >>= f = listConcatMap f xs
  (>>) = (*>)

instance MonadFail [] where
  fail _ = []

instance Foldable [] where
  foldr = listFoldr
  foldr' f z0 xs = listFoldl (\k x z -> let z' = f x z in prim'seq z' (k z')) id xs z0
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
  traverse f (x:xs) = liftA2 (:) (f x) (traverse f xs)

instance Eq a => Eq (NonEmpty a) where
  (a :| as) == (b :| bs) = a == b && as == bs

instance Ord a => Ord (NonEmpty a) where
  compare (a :| as) (b :| bs) = case compare a b of { EQ -> compare as bs; r -> r }

instance Show a => Show (NonEmpty a) where
  showsPrec d (a :| as) =
    showParen (d > 5) (showsPrec 6 a . showString " :| " . showsPrec 6 as)

instance Semigroup (NonEmpty a) where
  (a :| as) <> ~(b :| bs) = a :| (as ++ b : bs)

instance Functor NonEmpty where
  fmap f ~(a :| as) = f a :| map f as
  b <$ ~(_ :| as) = b :| (b <$ as)

instance Applicative NonEmpty where
  pure a = a :| []
  fs <*> xs = fs >>= \f -> xs >>= \x -> pure (f x)
  liftA2 f xs ys = xs >>= \x -> ys >>= \y -> pure (f x y)

instance Monad NonEmpty where
  ~(a :| as) >>= f = b :| (bs ++ bs')
    where
      b :| bs = f a
      bs' = as >>= \x -> case f x of c :| cs -> c : cs

instance Foldable NonEmpty where
  foldr f z ~(a :| as) = f a (listFoldr f z as)
  foldl f z (a :| as) = listFoldl f (f z a) as
  foldl1 f (a :| as) = listFoldl f a as

instance Traversable NonEmpty where
  traverse f ~(a :| as) = liftA2 (:|) (f a) (traverse f as)

instance Eq a => Eq (Maybe a) where
  Nothing == Nothing = True
  Just x == Just y = x == y
  _ == _ = False

instance Ord a => Ord (Maybe a) where
  Just x < Just y = x < y
  x < y = prim'isLess (compare x y)
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare Nothing Nothing = EQ
  compare Nothing (Just _) = LT
  compare (Just _) Nothing = GT
  compare (Just x) (Just y) = compare x y

instance Show a => Show (Maybe a) where
  showsPrec _ Nothing = showString "Nothing"
  showsPrec d (Just x) = showParen (d > 10) (showString "Just " . showsPrec 11 x)

instance Semigroup a => Semigroup (Maybe a) where
  Nothing <> b = b
  a <> Nothing = a
  Just a <> Just b = Just (a <> b)

instance Semigroup a => Monoid (Maybe a) where
  mempty = Nothing

instance Functor Maybe where
  fmap _ Nothing = Nothing
  fmap f (Just x) = Just (f x)

instance Applicative Maybe where
  pure = Just
  Just f <*> m = fmap f m
  Nothing <*> _ = Nothing
  liftA2 f (Just x) (Just y) = Just (f x y)
  liftA2 _ _ _ = Nothing
  Just _ *> m = m
  Nothing *> _ = Nothing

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
  Left x < Left y = x < y
  Right x < Right y = x < y
  x < y = prim'isLess (compare x y)
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (Left x) (Left y) = compare x y
  compare (Left _) (Right _) = LT
  compare (Right _) (Left _) = GT
  compare (Right x) (Right y) = compare x y

instance (Show a, Show b) => Show (Either a b) where
  showsPrec d (Left x) = showParen (d > 10) (showString "Left " . showsPrec 11 x)
  showsPrec d (Right x) = showParen (d > 10) (showString "Right " . showsPrec 11 x)

instance Semigroup (Either a b) where
  Left _ <> b = b
  a <> _ = a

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
  (a1, a2) < (b1, b2) = prim'lessThen (compare a1 b1) (a2 < b2)
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a, b) (c, d) = case compare a c of { EQ -> compare b d; r -> r }

instance (Show a, Show b) => Show (a, b) where
  showsPrec _ (a, b) s = '(' : shows a (',' : shows b (')' : s))

instance Functor ((,) a) where
  fmap f (x, y) = (x, f y)

instance Foldable ((,) a) where
  foldMap f (_, y) = f y
  foldr f z (_, y) = f y z

instance Traversable ((,) a) where
  traverse f (x, y) = (,) x <$> f y

instance (Eq a, Eq b, Eq c) => Eq (a, b, c) where
  (a, b, c) == (d, e, f) = a == d && b == e && c == f

instance (Ord a, Ord b, Ord c) => Ord (a, b, c) where
  (a1, a2, a3) < (b1, b2, b3) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (a3 < b3))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a, b, c) (d, e, f) = case compare a d of { EQ -> case compare b e of { EQ -> compare c f; r -> r }; r -> r }

instance (Show a, Show b, Show c) => Show (a, b, c) where
  showsPrec _ (a, b, c) s = '(' : shows a (',' : shows b (',' : shows c (')' : s)))

instance (Eq a1, Eq a2, Eq a3, Eq a4) => Eq (a1, a2, a3, a4) where
  (a1, a2, a3, a4) == (b1, b2, b3, b4) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4

instance (Ord a1, Ord a2, Ord a3, Ord a4) => Ord (a1, a2, a3, a4) where
  (a1, a2, a3, a4) < (b1, b2, b3, b4) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (a4 < b4)))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4) (b1, b2, b3, b4) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> compare a4 b4; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5) => Eq (a1, a2, a3, a4, a5) where
  (a1, a2, a3, a4, a5) == (b1, b2, b3, b4, b5) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5) => Ord (a1, a2, a3, a4, a5) where
  (a1, a2, a3, a4, a5) < (b1, b2, b3, b4, b5) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (prim'lessThen (compare a4 b4) (a5 < b5))))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4, a5) (b1, b2, b3, b4, b5) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> compare a5 b5; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6) => Eq (a1, a2, a3, a4, a5, a6) where
  (a1, a2, a3, a4, a5, a6) == (b1, b2, b3, b4, b5, b6) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6) => Ord (a1, a2, a3, a4, a5, a6) where
  (a1, a2, a3, a4, a5, a6) < (b1, b2, b3, b4, b5, b6) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (prim'lessThen (compare a4 b4) (prim'lessThen (compare a5 b5) (a6 < b6)))))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4, a5, a6) (b1, b2, b3, b4, b5, b6) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> compare a6 b6; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7) => Eq (a1, a2, a3, a4, a5, a6, a7) where
  (a1, a2, a3, a4, a5, a6, a7) == (b1, b2, b3, b4, b5, b6, b7) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7) => Ord (a1, a2, a3, a4, a5, a6, a7) where
  (a1, a2, a3, a4, a5, a6, a7) < (b1, b2, b3, b4, b5, b6, b7) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (prim'lessThen (compare a4 b4) (prim'lessThen (compare a5 b5) (prim'lessThen (compare a6 b6) (a7 < b7))))))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4, a5, a6, a7) (b1, b2, b3, b4, b5, b6, b7) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> compare a7 b7; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8) => Eq (a1, a2, a3, a4, a5, a6, a7, a8) where
  (a1, a2, a3, a4, a5, a6, a7, a8) == (b1, b2, b3, b4, b5, b6, b7, b8) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8) => Ord (a1, a2, a3, a4, a5, a6, a7, a8) where
  (a1, a2, a3, a4, a5, a6, a7, a8) < (b1, b2, b3, b4, b5, b6, b7, b8) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (prim'lessThen (compare a4 b4) (prim'lessThen (compare a5 b5) (prim'lessThen (compare a6 b6) (prim'lessThen (compare a7 b7) (a8 < b8)))))))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4, a5, a6, a7, a8) (b1, b2, b3, b4, b5, b6, b7, b8) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> compare a8 b8; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9) == (b1, b2, b3, b4, b5, b6, b7, b8, b9) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9) < (b1, b2, b3, b4, b5, b6, b7, b8, b9) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (prim'lessThen (compare a4 b4) (prim'lessThen (compare a5 b5) (prim'lessThen (compare a6 b6) (prim'lessThen (compare a7 b7) (prim'lessThen (compare a8 b8) (a9 < b9))))))))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9) (b1, b2, b3, b4, b5, b6, b7, b8, b9) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> compare a9 b9; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) < (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (prim'lessThen (compare a4 b4) (prim'lessThen (compare a5 b5) (prim'lessThen (compare a6 b6) (prim'lessThen (compare a7 b7) (prim'lessThen (compare a8 b8) (prim'lessThen (compare a9 b9) (a10 < b10)))))))))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> compare a10 b10; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10, Eq a11) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10 && a11 == b11

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10, Ord a11) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) < (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (prim'lessThen (compare a4 b4) (prim'lessThen (compare a5 b5) (prim'lessThen (compare a6 b6) (prim'lessThen (compare a7 b7) (prim'lessThen (compare a8 b8) (prim'lessThen (compare a9 b9) (prim'lessThen (compare a10 b10) (a11 < b11))))))))))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> case compare a10 b10 of { EQ -> compare a11 b11; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10, Eq a11, Eq a12) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10 && a11 == b11 && a12 == b12

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10, Ord a11, Ord a12) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) < (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (prim'lessThen (compare a4 b4) (prim'lessThen (compare a5 b5) (prim'lessThen (compare a6 b6) (prim'lessThen (compare a7 b7) (prim'lessThen (compare a8 b8) (prim'lessThen (compare a9 b9) (prim'lessThen (compare a10 b10) (prim'lessThen (compare a11 b11) (a12 < b12)))))))))))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> case compare a10 b10 of { EQ -> case compare a11 b11 of { EQ -> compare a12 b12; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10, Eq a11, Eq a12, Eq a13) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10 && a11 == b11 && a12 == b12 && a13 == b13

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10, Ord a11, Ord a12, Ord a13) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) < (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (prim'lessThen (compare a4 b4) (prim'lessThen (compare a5 b5) (prim'lessThen (compare a6 b6) (prim'lessThen (compare a7 b7) (prim'lessThen (compare a8 b8) (prim'lessThen (compare a9 b9) (prim'lessThen (compare a10 b10) (prim'lessThen (compare a11 b11) (prim'lessThen (compare a12 b12) (a13 < b13))))))))))))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> case compare a10 b10 of { EQ -> case compare a11 b11 of { EQ -> case compare a12 b12 of { EQ -> compare a13 b13; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10, Eq a11, Eq a12, Eq a13, Eq a14) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10 && a11 == b11 && a12 == b12 && a13 == b13 && a14 == b14

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10, Ord a11, Ord a12, Ord a13, Ord a14) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) < (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (prim'lessThen (compare a4 b4) (prim'lessThen (compare a5 b5) (prim'lessThen (compare a6 b6) (prim'lessThen (compare a7 b7) (prim'lessThen (compare a8 b8) (prim'lessThen (compare a9 b9) (prim'lessThen (compare a10 b10) (prim'lessThen (compare a11 b11) (prim'lessThen (compare a12 b12) (prim'lessThen (compare a13 b13) (a14 < b14)))))))))))))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> case compare a10 b10 of { EQ -> case compare a11 b11 of { EQ -> case compare a12 b12 of { EQ -> case compare a13 b13 of { EQ -> compare a14 b14; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

instance (Eq a1, Eq a2, Eq a3, Eq a4, Eq a5, Eq a6, Eq a7, Eq a8, Eq a9, Eq a10, Eq a11, Eq a12, Eq a13, Eq a14, Eq a15) => Eq (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) == (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15) = a1 == b1 && a2 == b2 && a3 == b3 && a4 == b4 && a5 == b5 && a6 == b6 && a7 == b7 && a8 == b8 && a9 == b9 && a10 == b10 && a11 == b11 && a12 == b12 && a13 == b13 && a14 == b14 && a15 == b15

instance (Ord a1, Ord a2, Ord a3, Ord a4, Ord a5, Ord a6, Ord a7, Ord a8, Ord a9, Ord a10, Ord a11, Ord a12, Ord a13, Ord a14, Ord a15) => Ord (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) where
  (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) < (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15) = prim'lessThen (compare a1 b1) (prim'lessThen (compare a2 b2) (prim'lessThen (compare a3 b3) (prim'lessThen (compare a4 b4) (prim'lessThen (compare a5 b5) (prim'lessThen (compare a6 b6) (prim'lessThen (compare a7 b7) (prim'lessThen (compare a8 b8) (prim'lessThen (compare a9 b9) (prim'lessThen (compare a10 b10) (prim'lessThen (compare a11 b11) (prim'lessThen (compare a12 b12) (prim'lessThen (compare a13 b13) (prim'lessThen (compare a14 b14) (a15 < b15))))))))))))))
  x > y = y < x
  x <= y = not (y < x)
  x >= y = not (x < y)
  compare (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) (b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15) = case compare a1 b1 of { EQ -> case compare a2 b2 of { EQ -> case compare a3 b3 of { EQ -> case compare a4 b4 of { EQ -> case compare a5 b5 of { EQ -> case compare a6 b6 of { EQ -> case compare a7 b7 of { EQ -> case compare a8 b8 of { EQ -> case compare a9 b9 of { EQ -> case compare a10 b10 of { EQ -> case compare a11 b11 of { EQ -> case compare a12 b12 of { EQ -> case compare a13 b13 of { EQ -> case compare a14 b14 of { EQ -> compare a15 b15; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }; r -> r }

-- The rest of the instances of the tuples, in the way of GHC (ADR 0197).
prim'showTuple :: [ShowS] -> ShowS
prim'showTuple ss = showChar '(' . listFoldr1 "prim'showTuple" (\s r -> s . showChar ',' . r) ss . showChar ')'

prim'readChar :: Char -> String -> [String]
prim'readChar c s = case dropWhile isSpaceChar s of
  x : rest | x == c -> [rest]
  _ -> []

-- A value after the character c.
prim'readAfter :: Read a => Char -> String -> [(a, String)]
prim'readAfter c s = [r | rest <- prim'readChar c s, r <- reads (dropWhile isSpaceChar rest)]

-- A tuple may be in more parentheses.
prim'readTuple :: (String -> [(a, String)]) -> String -> [(a, String)]
prim'readTuple p s =
  p s ++ [(x, u) | t <- prim'readChar '(' s, (x, t') <- prim'readTuple p t, u <- prim'readChar ')' t']

instance (Show a1, Show a2, Show a3, Show a4) => Show (a1, a2, a3, a4) where
  showsPrec _ (a1, a2, a3, a4) = prim'showTuple [shows a1, shows a2, shows a3, shows a4]

instance (Show a1, Show a2, Show a3, Show a4, Show a5) => Show (a1, a2, a3, a4, a5) where
  showsPrec _ (a1, a2, a3, a4, a5) = prim'showTuple [shows a1, shows a2, shows a3, shows a4, shows a5]

instance (Show a1, Show a2, Show a3, Show a4, Show a5, Show a6) => Show (a1, a2, a3, a4, a5, a6) where
  showsPrec _ (a1, a2, a3, a4, a5, a6) = prim'showTuple [shows a1, shows a2, shows a3, shows a4, shows a5, shows a6]

instance (Show a1, Show a2, Show a3, Show a4, Show a5, Show a6, Show a7) => Show (a1, a2, a3, a4, a5, a6, a7) where
  showsPrec _ (a1, a2, a3, a4, a5, a6, a7) = prim'showTuple [shows a1, shows a2, shows a3, shows a4, shows a5, shows a6, shows a7]

instance (Show a1, Show a2, Show a3, Show a4, Show a5, Show a6, Show a7, Show a8) => Show (a1, a2, a3, a4, a5, a6, a7, a8) where
  showsPrec _ (a1, a2, a3, a4, a5, a6, a7, a8) = prim'showTuple [shows a1, shows a2, shows a3, shows a4, shows a5, shows a6, shows a7, shows a8]

instance (Show a1, Show a2, Show a3, Show a4, Show a5, Show a6, Show a7, Show a8, Show a9) => Show (a1, a2, a3, a4, a5, a6, a7, a8, a9) where
  showsPrec _ (a1, a2, a3, a4, a5, a6, a7, a8, a9) = prim'showTuple [shows a1, shows a2, shows a3, shows a4, shows a5, shows a6, shows a7, shows a8, shows a9]

instance (Show a1, Show a2, Show a3, Show a4, Show a5, Show a6, Show a7, Show a8, Show a9, Show a10) => Show (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) where
  showsPrec _ (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) = prim'showTuple [shows a1, shows a2, shows a3, shows a4, shows a5, shows a6, shows a7, shows a8, shows a9, shows a10]

instance (Show a1, Show a2, Show a3, Show a4, Show a5, Show a6, Show a7, Show a8, Show a9, Show a10, Show a11) => Show (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) where
  showsPrec _ (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) = prim'showTuple [shows a1, shows a2, shows a3, shows a4, shows a5, shows a6, shows a7, shows a8, shows a9, shows a10, shows a11]

instance (Show a1, Show a2, Show a3, Show a4, Show a5, Show a6, Show a7, Show a8, Show a9, Show a10, Show a11, Show a12) => Show (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) where
  showsPrec _ (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) = prim'showTuple [shows a1, shows a2, shows a3, shows a4, shows a5, shows a6, shows a7, shows a8, shows a9, shows a10, shows a11, shows a12]

instance (Show a1, Show a2, Show a3, Show a4, Show a5, Show a6, Show a7, Show a8, Show a9, Show a10, Show a11, Show a12, Show a13) => Show (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) where
  showsPrec _ (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) = prim'showTuple [shows a1, shows a2, shows a3, shows a4, shows a5, shows a6, shows a7, shows a8, shows a9, shows a10, shows a11, shows a12, shows a13]

instance (Show a1, Show a2, Show a3, Show a4, Show a5, Show a6, Show a7, Show a8, Show a9, Show a10, Show a11, Show a12, Show a13, Show a14) => Show (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) where
  showsPrec _ (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) = prim'showTuple [shows a1, shows a2, shows a3, shows a4, shows a5, shows a6, shows a7, shows a8, shows a9, shows a10, shows a11, shows a12, shows a13, shows a14]

instance (Show a1, Show a2, Show a3, Show a4, Show a5, Show a6, Show a7, Show a8, Show a9, Show a10, Show a11, Show a12, Show a13, Show a14, Show a15) => Show (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) where
  showsPrec _ (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) = prim'showTuple [shows a1, shows a2, shows a3, shows a4, shows a5, shows a6, shows a7, shows a8, shows a9, shows a10, shows a11, shows a12, shows a13, shows a14, shows a15]

instance (Read a1, Read a2) => Read (a1, a2) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, s <- prim'readChar ')' s2])

instance (Read a1, Read a2, Read a3) => Read (a1, a2, a3) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, s <- prim'readChar ')' s3])

instance (Read a1, Read a2, Read a3, Read a4) => Read (a1, a2, a3, a4) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, s <- prim'readChar ')' s4])

instance (Read a1, Read a2, Read a3, Read a4, Read a5) => Read (a1, a2, a3, a4, a5) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4, a5), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, (a5, s5) <- prim'readAfter ',' s4, s <- prim'readChar ')' s5])

instance (Read a1, Read a2, Read a3, Read a4, Read a5, Read a6) => Read (a1, a2, a3, a4, a5, a6) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4, a5, a6), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, (a5, s5) <- prim'readAfter ',' s4, (a6, s6) <- prim'readAfter ',' s5, s <- prim'readChar ')' s6])

instance (Read a1, Read a2, Read a3, Read a4, Read a5, Read a6, Read a7) => Read (a1, a2, a3, a4, a5, a6, a7) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4, a5, a6, a7), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, (a5, s5) <- prim'readAfter ',' s4, (a6, s6) <- prim'readAfter ',' s5, (a7, s7) <- prim'readAfter ',' s6, s <- prim'readChar ')' s7])

instance (Read a1, Read a2, Read a3, Read a4, Read a5, Read a6, Read a7, Read a8) => Read (a1, a2, a3, a4, a5, a6, a7, a8) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4, a5, a6, a7, a8), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, (a5, s5) <- prim'readAfter ',' s4, (a6, s6) <- prim'readAfter ',' s5, (a7, s7) <- prim'readAfter ',' s6, (a8, s8) <- prim'readAfter ',' s7, s <- prim'readChar ')' s8])

instance (Read a1, Read a2, Read a3, Read a4, Read a5, Read a6, Read a7, Read a8, Read a9) => Read (a1, a2, a3, a4, a5, a6, a7, a8, a9) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4, a5, a6, a7, a8, a9), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, (a5, s5) <- prim'readAfter ',' s4, (a6, s6) <- prim'readAfter ',' s5, (a7, s7) <- prim'readAfter ',' s6, (a8, s8) <- prim'readAfter ',' s7, (a9, s9) <- prim'readAfter ',' s8, s <- prim'readChar ')' s9])

instance (Read a1, Read a2, Read a3, Read a4, Read a5, Read a6, Read a7, Read a8, Read a9, Read a10) => Read (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4, a5, a6, a7, a8, a9, a10), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, (a5, s5) <- prim'readAfter ',' s4, (a6, s6) <- prim'readAfter ',' s5, (a7, s7) <- prim'readAfter ',' s6, (a8, s8) <- prim'readAfter ',' s7, (a9, s9) <- prim'readAfter ',' s8, (a10, s10) <- prim'readAfter ',' s9, s <- prim'readChar ')' s10])

instance (Read a1, Read a2, Read a3, Read a4, Read a5, Read a6, Read a7, Read a8, Read a9, Read a10, Read a11) => Read (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, (a5, s5) <- prim'readAfter ',' s4, (a6, s6) <- prim'readAfter ',' s5, (a7, s7) <- prim'readAfter ',' s6, (a8, s8) <- prim'readAfter ',' s7, (a9, s9) <- prim'readAfter ',' s8, (a10, s10) <- prim'readAfter ',' s9, (a11, s11) <- prim'readAfter ',' s10, s <- prim'readChar ')' s11])

instance (Read a1, Read a2, Read a3, Read a4, Read a5, Read a6, Read a7, Read a8, Read a9, Read a10, Read a11, Read a12) => Read (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, (a5, s5) <- prim'readAfter ',' s4, (a6, s6) <- prim'readAfter ',' s5, (a7, s7) <- prim'readAfter ',' s6, (a8, s8) <- prim'readAfter ',' s7, (a9, s9) <- prim'readAfter ',' s8, (a10, s10) <- prim'readAfter ',' s9, (a11, s11) <- prim'readAfter ',' s10, (a12, s12) <- prim'readAfter ',' s11, s <- prim'readChar ')' s12])

instance (Read a1, Read a2, Read a3, Read a4, Read a5, Read a6, Read a7, Read a8, Read a9, Read a10, Read a11, Read a12, Read a13) => Read (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, (a5, s5) <- prim'readAfter ',' s4, (a6, s6) <- prim'readAfter ',' s5, (a7, s7) <- prim'readAfter ',' s6, (a8, s8) <- prim'readAfter ',' s7, (a9, s9) <- prim'readAfter ',' s8, (a10, s10) <- prim'readAfter ',' s9, (a11, s11) <- prim'readAfter ',' s10, (a12, s12) <- prim'readAfter ',' s11, (a13, s13) <- prim'readAfter ',' s12, s <- prim'readChar ')' s13])

instance (Read a1, Read a2, Read a3, Read a4, Read a5, Read a6, Read a7, Read a8, Read a9, Read a10, Read a11, Read a12, Read a13, Read a14) => Read (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, (a5, s5) <- prim'readAfter ',' s4, (a6, s6) <- prim'readAfter ',' s5, (a7, s7) <- prim'readAfter ',' s6, (a8, s8) <- prim'readAfter ',' s7, (a9, s9) <- prim'readAfter ',' s8, (a10, s10) <- prim'readAfter ',' s9, (a11, s11) <- prim'readAfter ',' s10, (a12, s12) <- prim'readAfter ',' s11, (a13, s13) <- prim'readAfter ',' s12, (a14, s14) <- prim'readAfter ',' s13, s <- prim'readChar ')' s14])

instance (Read a1, Read a2, Read a3, Read a4, Read a5, Read a6, Read a7, Read a8, Read a9, Read a10, Read a11, Read a12, Read a13, Read a14, Read a15) => Read (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) where
  readsPrec _ = prim'readTuple (\s0 ->
    [((a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15), s) | (a1, s1) <- prim'readAfter '(' s0, (a2, s2) <- prim'readAfter ',' s1, (a3, s3) <- prim'readAfter ',' s2, (a4, s4) <- prim'readAfter ',' s3, (a5, s5) <- prim'readAfter ',' s4, (a6, s6) <- prim'readAfter ',' s5, (a7, s7) <- prim'readAfter ',' s6, (a8, s8) <- prim'readAfter ',' s7, (a9, s9) <- prim'readAfter ',' s8, (a10, s10) <- prim'readAfter ',' s9, (a11, s11) <- prim'readAfter ',' s10, (a12, s12) <- prim'readAfter ',' s11, (a13, s13) <- prim'readAfter ',' s12, (a14, s14) <- prim'readAfter ',' s13, (a15, s15) <- prim'readAfter ',' s14, s <- prim'readChar ')' s15])

instance (Bounded a1, Bounded a2) => Bounded (a1, a2) where
  minBound = (minBound, minBound)
  maxBound = (maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3) => Bounded (a1, a2, a3) where
  minBound = (minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4) => Bounded (a1, a2, a3, a4) where
  minBound = (minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4, Bounded a5) => Bounded (a1, a2, a3, a4, a5) where
  minBound = (minBound, minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4, Bounded a5, Bounded a6) => Bounded (a1, a2, a3, a4, a5, a6) where
  minBound = (minBound, minBound, minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4, Bounded a5, Bounded a6, Bounded a7) => Bounded (a1, a2, a3, a4, a5, a6, a7) where
  minBound = (minBound, minBound, minBound, minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4, Bounded a5, Bounded a6, Bounded a7, Bounded a8) => Bounded (a1, a2, a3, a4, a5, a6, a7, a8) where
  minBound = (minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4, Bounded a5, Bounded a6, Bounded a7, Bounded a8, Bounded a9) => Bounded (a1, a2, a3, a4, a5, a6, a7, a8, a9) where
  minBound = (minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4, Bounded a5, Bounded a6, Bounded a7, Bounded a8, Bounded a9, Bounded a10) => Bounded (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10) where
  minBound = (minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4, Bounded a5, Bounded a6, Bounded a7, Bounded a8, Bounded a9, Bounded a10, Bounded a11) => Bounded (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11) where
  minBound = (minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4, Bounded a5, Bounded a6, Bounded a7, Bounded a8, Bounded a9, Bounded a10, Bounded a11, Bounded a12) => Bounded (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12) where
  minBound = (minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4, Bounded a5, Bounded a6, Bounded a7, Bounded a8, Bounded a9, Bounded a10, Bounded a11, Bounded a12, Bounded a13) => Bounded (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13) where
  minBound = (minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4, Bounded a5, Bounded a6, Bounded a7, Bounded a8, Bounded a9, Bounded a10, Bounded a11, Bounded a12, Bounded a13, Bounded a14) => Bounded (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14) where
  minBound = (minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound)

instance (Bounded a1, Bounded a2, Bounded a3, Bounded a4, Bounded a5, Bounded a6, Bounded a7, Bounded a8, Bounded a9, Bounded a10, Bounded a11, Bounded a12, Bounded a13, Bounded a14, Bounded a15) => Bounded (a1, a2, a3, a4, a5, a6, a7, a8, a9, a10, a11, a12, a13, a14, a15) where
  minBound = (minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound, minBound)
  maxBound = (maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound, maxBound)

instance (Semigroup a1, Semigroup a2) => Semigroup (a1, a2) where
  (a1, a2) <> (b1, b2) = (a1 <> b1, a2 <> b2)
  stimes n (a1, a2) = (stimes n a1, stimes n a2)

instance (Monoid a1, Monoid a2) => Monoid (a1, a2) where
  mempty = (mempty, mempty)

instance (Semigroup a1, Semigroup a2, Semigroup a3) => Semigroup (a1, a2, a3) where
  (a1, a2, a3) <> (b1, b2, b3) = (a1 <> b1, a2 <> b2, a3 <> b3)
  stimes n (a1, a2, a3) = (stimes n a1, stimes n a2, stimes n a3)

instance (Monoid a1, Monoid a2, Monoid a3) => Monoid (a1, a2, a3) where
  mempty = (mempty, mempty, mempty)

instance (Semigroup a1, Semigroup a2, Semigroup a3, Semigroup a4) => Semigroup (a1, a2, a3, a4) where
  (a1, a2, a3, a4) <> (b1, b2, b3, b4) = (a1 <> b1, a2 <> b2, a3 <> b3, a4 <> b4)
  stimes n (a1, a2, a3, a4) = (stimes n a1, stimes n a2, stimes n a3, stimes n a4)

instance (Monoid a1, Monoid a2, Monoid a3, Monoid a4) => Monoid (a1, a2, a3, a4) where
  mempty = (mempty, mempty, mempty, mempty)

instance (Semigroup a1, Semigroup a2, Semigroup a3, Semigroup a4, Semigroup a5) => Semigroup (a1, a2, a3, a4, a5) where
  (a1, a2, a3, a4, a5) <> (b1, b2, b3, b4, b5) = (a1 <> b1, a2 <> b2, a3 <> b3, a4 <> b4, a5 <> b5)
  stimes n (a1, a2, a3, a4, a5) = (stimes n a1, stimes n a2, stimes n a3, stimes n a4, stimes n a5)

instance (Monoid a1, Monoid a2, Monoid a3, Monoid a4, Monoid a5) => Monoid (a1, a2, a3, a4, a5) where
  mempty = (mempty, mempty, mempty, mempty, mempty)

-- IO -----------------------------------------------------------------------------------

instance Functor IO where
  fmap f m = prim'ioBind m (\x -> prim'ioPure (f x))

instance Applicative IO where
  pure = prim'ioPure
  mf <*> mx = prim'ioBind mf (\f -> prim'ioBind mx (\x -> prim'ioPure (f x)))
  liftA2 f mx my = prim'ioBind mx (\x -> prim'ioBind my (\y -> prim'ioPure (f x y)))
  (*>) = prim'ioThen

instance Monad IO where
  (>>=) = prim'ioBind
  (>>) = prim'ioThen
  return = prim'ioPure

-- Functions from `r` (ADR 0197).
instance Functor ((->) r) where
  fmap f g = \x -> f (g x)

instance Applicative ((->) r) where
  pure x = \_ -> x
  f <*> g = \x -> f x (g x)
  liftA2 q f g = \x -> q (f x) (g x)

instance Monad ((->) r) where
  f >>= k = \r -> k (f r) r

instance Semigroup b => Semigroup (a -> b) where
  f <> g = \x -> f x <> g x
  stimes n f = \e -> stimes n (f e)

instance Monoid b => Monoid (a -> b) where
  mempty = \_ -> mempty
  mconcat fs = \x -> mconcat (map (\f -> f x) fs)

instance Functor ((,,) a1 a2) where
  fmap f (x1, x2, y) = (x1, x2, f y)

instance Functor ((,,,) a1 a2 a3) where
  fmap f (x1, x2, x3, y) = (x1, x2, x3, f y)

instance Functor ((,,,,) a1 a2 a3 a4) where
  fmap f (x1, x2, x3, x4, y) = (x1, x2, x3, x4, f y)

instance Functor ((,,,,,) a1 a2 a3 a4 a5) where
  fmap f (x1, x2, x3, x4, x5, y) = (x1, x2, x3, x4, x5, f y)

instance Functor ((,,,,,,) a1 a2 a3 a4 a5 a6) where
  fmap f (x1, x2, x3, x4, x5, x6, y) = (x1, x2, x3, x4, x5, x6, f y)

instance Monoid a1 => Applicative ((,) a1) where
  pure x = (mempty, x)
  (x1, f) <*> (y1, x) = (x1 <> y1, f x)
  liftA2 f (x1, x) (y1, y) = (x1 <> y1, f x y)

instance Monoid a1 => Monad ((,) a1) where
  (x1, a) >>= k = case k a of (y1, b) -> (x1 <> y1, b)

instance (Monoid a1, Monoid a2) => Applicative ((,,) a1 a2) where
  pure x = (mempty, mempty, x)
  (x1, x2, f) <*> (y1, y2, x) = (x1 <> y1, x2 <> y2, f x)
  liftA2 f (x1, x2, x) (y1, y2, y) = (x1 <> y1, x2 <> y2, f x y)

instance (Monoid a1, Monoid a2) => Monad ((,,) a1 a2) where
  (x1, x2, a) >>= k = case k a of (y1, y2, b) -> (x1 <> y1, x2 <> y2, b)

instance (Monoid a1, Monoid a2, Monoid a3) => Applicative ((,,,) a1 a2 a3) where
  pure x = (mempty, mempty, mempty, x)
  (x1, x2, x3, f) <*> (y1, y2, y3, x) = (x1 <> y1, x2 <> y2, x3 <> y3, f x)
  liftA2 f (x1, x2, x3, x) (y1, y2, y3, y) = (x1 <> y1, x2 <> y2, x3 <> y3, f x y)

instance (Monoid a1, Monoid a2, Monoid a3) => Monad ((,,,) a1 a2 a3) where
  (x1, x2, x3, a) >>= k = case k a of (y1, y2, y3, b) -> (x1 <> y1, x2 <> y2, x3 <> y3, b)

instance Semigroup a => Semigroup (IO a) where
  a <> b = a >>= \x -> b >>= \y -> return (x <> y)

instance Monoid a => Monoid (IO a) where
  mempty = return mempty

instance MonadFail IO where
  fail s = prim'ioBind (prim'ioPure s) (\m -> prim'raiseUserError m)

-- Functions ----------------------------------------------------------------------------

error :: String -> a
error s = prim'error s

-- The messages have no stack trace anyway.
errorWithoutStackTrace :: String -> a
errorWithoutStackTrace = error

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

-- `Data.Char` exports it. A quote stays as it is.
showLitChar :: Char -> ShowS
showLitChar c s
  | prim'ord c > 127 = '\\' : shows (prim'ord c) (protectEsc (\d -> d >= '0' && d <= '9') s)
  | c == '\DEL' = showString "\\DEL" s
  | c == '\\' = showString "\\\\" s
  | c >= ' ' = c : s
  | c == '\SO' = showString "\\SO" (protectEsc (== 'H') s)
  | c >= '\a' && c <= '\r' = '\\' : ("abtnvfr" !! (prim'ord c - 7)) : s
  | otherwise = '\\' : showString (prim'asciiNames !! prim'ord c) s

prim'asciiNames :: [String]
prim'asciiNames =
  [ "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "BEL", "BS", "HT", "LF", "VT", "FF", "CR", "SO", "SI"
  , "DLE", "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM", "SUB", "ESC", "FS", "GS", "RS", "US" ]

showLitString :: String -> ShowS
showLitString [] s = s
showLitString (c:cs) s
  | c == '"' = '\\' : '"' : showLitString cs s
  | otherwise = showLitChar c (showLitString cs s)

-- `\&` between a numeric escape and a digit, and between `\SO` and `H`.
protectEsc :: (Char -> Bool) -> String -> String
protectEsc p s = case s of
  (c:_) | p c -> '\\' : '&' : s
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
realToFrac x = prim'fromReal (prim'toReal x)

-- The functions on a Foldable go through `toList`, which costs one call for a list and gives
-- the elements lazily for the others (ADR 0197).

mapM_ :: (Foldable t, Monad m) => (a -> m b) -> t a -> m ()
mapM_ f t = listMapM_ f (toList t)

listMapM_ :: Monad m => (a -> m b) -> [a] -> m ()
listMapM_ _ [] = return ()
listMapM_ f (x:xs) = f x >> listMapM_ f xs

sequence_ :: (Foldable t, Monad m) => t (m a) -> m ()
sequence_ t = listMapM_ id (toList t)

-- `stimes` for n > 0 by doubling, in the order of GHC.
stimesPositive :: (Integral b, Semigroup a) => b -> a -> a
stimesPositive n x
  | even n = stimesPositive (n `quot` 2) (x <> x)
  | n == 1 = x
  | otherwise = stimesOnto (n `quot` 2) (x <> x) x

stimesOnto :: (Integral b, Semigroup a) => b -> a -> a -> a
stimesOnto n x z
  | even n = stimesOnto (n `quot` 2) (x <> x) z
  | n == 1 = x <> z
  | otherwise = stimesOnto (n `quot` 2) (x <> x) (x <> z)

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

concat :: Foldable t => t [a] -> [a]
concat t = listConcatMap id (toList t)

concatMap :: Foldable t => (a -> [b]) -> t a -> [b]
concatMap f t = listConcatMap f (toList t)

-- The lowering of list comprehensions uses this one too.
listConcatMap :: (a -> [b]) -> [a] -> [b]
listConcatMap _ [] = []
listConcatMap f (x:xs) = case f x of
  -- A loop over the empty lists: a list comprehension may skip many elements.
  [] -> listConcatMap f xs
  ys -> ys ++ listConcatMap f xs

-- The recursion is in a branch of `if`: as an operand of `||` or `&&` it would not be a tail
-- call, and wasm would run out of stack at some thousands of elements.
listElem :: Eq a => a -> [a] -> Bool
listElem _ [] = False
listElem x (y:ys) = if x == y then True else listElem x ys

notElem :: (Foldable t, Eq a) => a -> t a -> Bool
notElem x t = not (elem x t)

lookup :: Eq a => a -> [(a, b)] -> Maybe b
lookup _ [] = Nothing
lookup k ((k', v):rest) = if k == k' then Just v else lookup k rest

replicate :: Int -> a -> [a]
replicate n x = if n <= 0 then [] else x : replicate (n - 1) x

and, or :: Foldable t => t Bool -> Bool
and t = listAll id (toList t)
or t = listAny id (toList t)

any, all :: Foldable t => (a -> Bool) -> t a -> Bool
any p t = listAny p (toList t)
all p t = listAll p (toList t)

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

-- The pair is as lazy as that of GHC, but the rest is found with a loop. In the usual form,
-- `let (ys, zs) = span p xs' in (x : ys, zs)`, the rest waits in one thunk for each element, and
-- wasm runs out of stack at some thousands of elements. The two parts share the answers of `p`.
span, break :: (a -> Bool) -> [a] -> ([a], [a])
span _ [] = ([], [])
span p xs@(x:xs')
  | p x = let answers = map p xs' in (x : listTakeTrue answers xs', listDropTrue answers xs')
  | otherwise = ([], xs)
break p = span (not . p)

listTakeTrue, listDropTrue :: [Bool] -> [a] -> [a]
listTakeTrue (b:bs) (x:xs) = if b then x : listTakeTrue bs xs else []
listTakeTrue _ _ = []
listDropTrue (b:bs) xs@(_:xs') = if b then listDropTrue bs xs' else xs
listDropTrue _ _ = []

splitAt :: Int -> [a] -> ([a], [a])
splitAt n xs = (take n xs, drop n xs)

unzip :: [(a, b)] -> ([a], [b])
unzip ps = (map fst ps, map snd ps)

zip3 :: [a] -> [b] -> [c] -> [(a, b, c)]
zip3 (a:as) (b:bs) (c:cs) = (a, b, c) : zip3 as bs cs
zip3 _ _ _ = []

zipWith3 :: (a -> b -> c -> d) -> [a] -> [b] -> [c] -> [d]
zipWith3 f (a:as) (b:bs) (c:cs) = f a b c : zipWith3 f as bs cs
zipWith3 _ _ _ _ = []

lines :: String -> [String]
lines [] = []
lines s = let (l, s') = break (== '\n') s in l : (case s' of
  [] -> []
  _:rest -> lines rest)

unlines :: [String] -> String
unlines ls = listConcatMap (\l -> l ++ "\n") ls

words :: String -> [String]
words s = case dropWhile isSpaceChar s of
  [] -> []
  s' -> case break isSpaceChar s' of (w, rest) -> w : words rest

unwords :: [String] -> String
unwords [] = ""
unwords [w] = w
unwords (w:ws) = w ++ ' ' : unwords ws

-- The 22 spaces of Unicode (ADR 0197).
isSpaceChar :: Char -> Bool
isSpaceChar c =
  let n = prim'ord c
  in if n < 128
       then n == 32 || (n >= 9 && n <= 13)
       else n == 160 || n == 5760 || (n >= 8192 && n <= 8202) || n == 8239 || n == 8287 || n == 12288

until :: (a -> Bool) -> (a -> a) -> a -> a
until p f x = if p x then x else until p f (f x)

asTypeOf :: a -> a -> a
asTypeOf x _ = x

(^^) :: (Fractional a, Integral b) => a -> b -> a
x ^^ n = if n >= 0 then x ^ n else recip (x ^ negate n)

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
gcd = prim'gcd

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

-- The bits of a Double (ADR 0181) -----------------------------------------------------

-- The exponent field of a Double, whose sign is dropped.
prim'exponentField :: Double -> Int
prim'exponentField x = prim'andInt (prim'lshrWord (prim'doubleToBits x) 52) 2047

-- 2^k for -1074 <= k <= 1023.
prim'pow2 :: Int -> Double
prim'pow2 k
  | k >= -1022 = prim'bitsToDouble (prim'shiftLInt (k + 1023) 52)
  | otherwise = prim'bitsToDouble (prim'shiftLInt 1 (k + 1074))

-- x * 2^k for any k, when the result needs no rounding.
prim'scaleExact :: Int -> Double -> Double
prim'scaleExact !k !x
  | k > 900 = if k > 2100 then x * prim'pow2 1023 * prim'pow2 1023 * prim'pow2 1023
              else prim'scaleExact (k - 900) (x * prim'pow2 900)
  | k < -900 = if k < -2200 then x * 0.0 else prim'scaleExact (k + 900) (x * prim'pow2 (-900))
  | otherwise = x * prim'pow2 k

-- (m, e) with x = m * 2^e for a finite x > 0. m has 53 bits, or fewer for a subnormal x.
prim'splitDouble :: Double -> (# Int, Int #)
prim'splitDouble !x =
  let !b = prim'doubleToBits x
      !k = prim'andInt (prim'lshrWord b 52) 2047
      !m = prim'andInt b 4503599627370495
  in if k == 0 then (# m, -1074 #) else (# prim'orInt m 4503599627370496, k - 1075 #)

-- The same without the zeros at the end of m.
prim'splitOdd :: Double -> (# Int, Int #)
prim'splitOdd x = case prim'splitDouble x of (# m, e #) -> prim'dropZeros m e

prim'dropZeros :: Int -> Int -> (# Int, Int #)
prim'dropZeros !m !e
  | prim'andInt m 65535 == 0 = prim'dropZeros (prim'lshrWord m 16) (e + 16)
  | prim'andInt m 1 == 0 = prim'dropZeros (prim'lshrWord m 1) (e + 1)
  | otherwise = (# m, e #)

-- The number of bits of n > 0.
prim'intBits :: Int -> Int
prim'intBits n = prim'integerBits (prim'intToInteger n)

-- The floor of an x whose floor is an Int.
prim'floorInt :: Double -> Int
prim'floorInt !x =
  let !n = prim'truncDouble x
  in if prim'intToDouble n > x then n - 1 else n

-- The number of the format with p digits and the least exponent minE of the last digit that is
-- nearest to m * 2^e, rounded once, ties to even. A Float too large for the format is not
-- infinite yet: the conversion to Float makes it so.
prim'nearestScaled :: Int -> Int -> Integer -> Int -> Double
prim'nearestScaled p minE m e
  | m < 0 = negate (prim'nearestMagnitude p minE (negate m) e)
  | otherwise = prim'nearestMagnitude p minE m e

prim'nearestMagnitude :: Int -> Int -> Integer -> Int -> Double
prim'nearestMagnitude !p !minE !m !e
  | bits == 0 = 0.0
  | e + bits > 1100 = prim'infinity
  | e + bits < -1100 = 0.0
  | drop' <= 0 = prim'scaleExact e (prim'intToDouble (prim'integerSmallVal m))
  | otherwise =
      let !q = prim'shiftRInteger m drop'
          !rest = m - prim'shiftLInteger q drop'
          !half = prim'shiftLInteger 1 (drop' - 1)
          !n = prim'integerSmallVal q
          !up = if rest == half then prim'andInt n 1 else if rest > half then 1 else 0
      in prim'scaleExact (e + drop') (prim'intToDouble (n + up))
  where
    !bits = prim'integerBits m
    !drop' = if bits - p > minE - e then bits - p else minE - e

prim'nearestDouble :: Integer -> Int -> Double
prim'nearestDouble = prim'nearestScaled 53 (-1074)

-- The number of the format that is nearest to n / d for n >= 0 and d > 0. The quotient keeps two
-- bits more than the format, and its last bit is 1 when the division leaves a rest.
prim'nearestRatio :: Int -> Int -> Integer -> Integer -> Double
prim'nearestRatio p minE n d =
  let !k = p + 2 + prim'integerBits d - prim'integerBits n
      !up = if k > 0 then k else 0
      !down = if k < 0 then negate k else 0
      !num = prim'shiftLInteger n up
      !den = prim'shiftLInteger d down
      !q = prim'quotInteger num den
      !exact = q * den == num
      !sticky = q + q + (if exact then 0 else 1)
  in prim'nearestScaled p minE sticky (negate k - 1)

-- The number of n digits of 6 bits from the byte i on. acc holds the digits before them.
prim'packedInt :: Packed -> Int -> Int -> Int -> Int
prim'packedInt !t !i !n !acc
  | n == 0 = acc
  | otherwise =
      let !d = prim'andInt (prim'packedByte t i) 63
      in prim'packedInt t (i + 1) (n - 1) (prim'orInt (prim'shiftLInt acc 6) d)

-- The rows of a table of Doubles, each of which has 11 digits.
prim'tablePair :: Packed -> Int -> (# Double, Double #)
prim'tablePair !t !i =
  let !h = prim'bitsToDouble (prim'packedInt t (22 * i) 11 0)
      !l = prim'bitsToDouble (prim'packedInt t (22 * i + 11) 11 0)
  in (# h, l #)

prim'tableTriple :: Packed -> Int -> (# Double, Double, Double #)
prim'tableTriple !t !i =
  let !a = prim'bitsToDouble (prim'packedInt t (33 * i) 11 0)
      !b = prim'bitsToDouble (prim'packedInt t (33 * i + 11) 11 0)
      !c = prim'bitsToDouble (prim'packedInt t (33 * i + 22) 11 0)
  in (# a, b, c #)

prim'infinity, prim'nan :: Double
prim'infinity = 1.0 / 0.0
prim'nan = 0.0 / 0.0

-- The functions of Floating (ADR 0181) ------------------------------------------------
--
-- Every function gives the Double nearest to the true value. The short computation finds the
-- value as the sum of two Doubles, h + l, and a bound e of the error. When h + (l - e) and
-- h + (l + e) are the same Double, it is the result. Otherwise the long computation takes over:
-- it works on integers, and doubles its digits until the result is certain.
--
-- scripts/check-float-functions.py holds a copy of both, and compares them with each other and
-- with the values of Python's `decimal`. A change here needs the same change there.
--
-- The functions rely on the order of the operations as it is written, and on one rounding for
-- each of them.
--
-- The bounds of the error follow from u = 2^-53, the greatest relative error of one rounding. The
-- comments of the parts count the roundings of the parts of a value that are not exact, at the
-- greatest argument r of the polynomial. Smaller arguments give smaller errors. The operations on
-- pairs (pairAdd and the ones after it) have at most 14 roundings of numbers below 2 * u times
-- their operands, so their errors are below 2^-100 and do not count.

-- The Double of h + l when the error e does not change it, and NaN otherwise.
prim'certain :: Double -> Double -> Double -> Double
prim'certain !h !l !e =
  let !low = h + (l - e)
      !high = h + (l + e)
  in if low == high then low else prim'nan

-- a + b as a sum of two Doubles, without an error.
prim'twoSum :: Double -> Double -> (# Double, Double #)
prim'twoSum !a !b =
  let !s = a + b
      !t = s - a
      !e = (a - (s - t)) + (b - t)
  in (# s, e #)

-- The same for a = 0 or abs a >= abs b.
prim'quickSum :: Double -> Double -> (# Double, Double #)
prim'quickSum !a !b =
  let !s = a + b
      !e = b - (s - a)
  in (# s, e #)

-- a * b as a sum of two Doubles, without an error, by the splitting of Dekker.
prim'twoProduct :: Double -> Double -> (# Double, Double #)
prim'twoProduct !a !b =
  let !p = a * b
      !s = 134217729.0 * a
      !ah = s - (s - a)
      !al = a - ah
      !t = 134217729.0 * b
      !bh = t - (t - b)
      !bl = b - bh
      !e = ((ah * bh - p) + ah * bl + al * bh) + al * bl
  in (# p, e #)

-- The sum, the product, the quotient and the square root of sums of two Doubles.

prim'pairAdd :: Double -> Double -> Double -> Double -> (# Double, Double #)
prim'pairAdd !xh !xl !yh !yl = case prim'twoSum xh yh of
  (# s, e #) -> prim'quickSum s (e + (xl + yl))

prim'pairMul :: Double -> Double -> Double -> Double -> (# Double, Double #)
prim'pairMul !xh !xl !yh !yl = case prim'twoProduct xh yh of
  (# p, e #) -> prim'quickSum p (e + (xh * yl + xl * yh))

prim'pairDiv :: Double -> Double -> Double -> Double -> (# Double, Double #)
prim'pairDiv !xh !xl !yh !yl =
  let !q = xh / yh
  in case prim'twoProduct q yh of
      (# p, e #) -> prim'quickSum q (((xh - p) - e + xl - q * yl) / yh)

prim'pairSqrt :: Double -> Double -> (# Double, Double #)
prim'pairSqrt !xh !xl
  | xh == 0.0 = (# 0.0, 0.0 #)
  | otherwise =
      let !a = prim'sqrtDouble xh
      in case prim'twoProduct a a of
          (# p, e #) -> prim'quickSum a (((xh - p) - e + xl) / (a + a))

-- (a, b, k) with exp (h + l) = (a + b) * 2^k.
--
-- The relative error is below 2.0e-20, and 2^-65 = 2.7e-20. r = rh + rl is at most
-- log 2 / 128 = 0.00542, and p = r^2 / 2 + r^3 / 6 + ... is at most 1.47e-5. In units of the table
-- value th:
--   the value of p, with 4 roundings               4 u p   = 6.6e-21
--   p of rh alone instead of rh + rl               u r^2   = 3.3e-21
--   tl * p, which is left out                      u p     = 1.6e-21
--   p + rl, its product with th, and three sums    5 u p   = 8.2e-21
--   the first term left out, r^8 / 8!, and the constants     < 1.0e-22
-- The sum is 1.98e-20.
prim'expPart :: Double -> Double -> (# Double, Double, Int #)
prim'expPart !h !l =
  let !i = prim'floorInt (h * prim'expInverse + 0.5)
      !n = prim'intToDouble i
  in case prim'twoSum (h - n * prim'expStep1) (l - n * prim'expStep2) of
    (# rh, rl #) -> case prim'tablePair prim'expTable (prim'andInt i 63) of
      (# th, tl #) -> case prim'twoProduct th rh of
        (# ph, pl #) -> case prim'quickSum th ph of
          (# a, b #) ->
            let !p = rh * rh * prim'expPoly rh
            in case prim'quickSum a (b + (pl + tl + th * (p + rl) + tl * rh)) of
                (# c, d #) -> (# c, d, prim'shiftRInt i 6 #)

-- exp h - 1.
--
-- Below 0.0054, h + h^2 / 2 is exact, and the rest v = h^3 / 6 + ... is at most 2.7e-8. It has 5
-- roundings, and two sums follow: 7 u v = 2.1e-23, which is 3.9e-21 of the result. From 0.0054 on
-- the error is the one of exp h, which is 2.0e-20 * (1 + abs (exp h - 1)) at most. So it is below
-- 2^-63 of the result, plus 2^-65.
prim'expm1Part :: Double -> (# Double, Double #)
prim'expm1Part !h
  | prim'absDouble h < 0.0054 =
      case prim'twoProduct h h of
        (# qh, ql #) -> case prim'quickSum h (0.5 * qh) of
          (# a, b #) ->
            prim'quickSum a (b + (0.5 * ql + h * qh * prim'expm1Poly h))
  | otherwise = case prim'expPart h 0.0 of
      (# a, b, k #) ->
        let !p = prim'pow2 k
        in prim'pairAdd (-1.0) 0.0 (a * p) (b * p)

-- log (1 + zh + zl) for a small zh.
--
-- z - z^2 / 2 is exact, except for zl^2 / 2. The rest w = z^3 / 3 - ... is at most 1.6e-7 for the
-- greatest z, 2^-7. It has 5 roundings, and two sums follow: 7 u w = 1.25e-22. The cube of zh
-- alone leaves out u z^3 = 5.3e-23, and the first term left out is z^11 / 11 = 6e-25. The sum is
-- 1.8e-22, which is 2.3e-20 of the result, and 1.6e-20 if zl = 0.
prim'log1pSeries :: Double -> Double -> (# Double, Double #)
prim'log1pSeries !zh !zl =
  case prim'twoProduct zh zh of
    (# qh, ql #) -> case prim'quickSum zh (-0.5 * qh) of
      (# a, b #) ->
        let !d = b + (zl - 0.5 * ql - zh * zl + zh * qh * prim'logPoly zh)
        in (# a, d #)

-- log ((h + l) * 2^extra) for h > 0.
--
-- r has 9 bits, so r * m - 1 is exact. With r = 1 and no power of 2 the error is the one of the
-- series. Otherwise z is at most 0.0062, or 0.0040 next to 1, and the result is at least 0.0077.
-- Four sums with numbers near w follow the series, so the error is 12 u w + u z^3, which is at most
-- 4.3e-21 of the result. n has at most 11 bits, and ln2High 42, so their product is exact. In all,
-- the relative error is below 2^-65 = 2.7e-20 for l = 0, and below 2^-64 for the others.
prim'logPart :: Double -> Double -> Int -> (# Double, Double #)
prim'logPart !h !l !extra
  | prim'exponentField h == 0 = prim'logPart (h * 18014398509481984.0) (l * 18014398509481984.0) (extra - 54)
  | otherwise =
      let !b = prim'doubleToBits h
          !half = prim'bitsToDouble (prim'orInt (prim'andInt b 4503599627370495) 4602678819172646912)
          !low = half < 0.7071067811865476
          !m = if low then half + half else half
          !k = prim'lshrWord b 52 - (if low then 1023 else 1022)
          !k2 = prim'shiftRInt k 1
          !l' = l * prim'pow2 (negate k2) * prim'pow2 (k2 - k)
          !n = prim'intToDouble (k + extra)
      in case prim'tableTriple prim'logTable (prim'truncDouble (m * 128.0) - 90) of
        (# r, th, tl #) -> case prim'twoProduct r m of
          (# ph, pl #) -> case prim'twoSum (ph - 1.0) (pl + r * l') of
            (# zh, zl #) -> case prim'log1pSeries zh zl of
              (# a, d #) ->
                if n == 0.0 && r == 1.0 then prim'quickSum a d else
                case prim'twoSum (n * prim'ln2High) th of
                  (# s, e #) -> case prim'twoSum s a of
                    (# t, f #) ->
                      prim'quickSum t (f + (e + (d + tl + n * prim'ln2Low)))

-- log (1 + h + l). The relative error is below 2^-64, as for the two parts that it uses. An h with
-- an error is positive, and its error does not grow, since h / (1 + h) is at most log (1 + h).
prim'log1pPart :: Double -> Double -> (# Double, Double #)
prim'log1pPart !h !l
  | prim'absDouble h < 0.0077 = case prim'log1pSeries h l of (# a, b #) -> prim'quickSum a b
  | otherwise = case prim'twoSum 1.0 h of
      (# s, e #) -> case prim'quickSum s (e + l) of (# a, b #) -> prim'logPart a b 0

-- The sine and the cosine of x > 0, and the part of the error from taking out the multiple of
-- pi / 128.
--
-- Below 3e4 the multiple n has at most 21 bits, and the first two steps have 31 and 32, so the
-- products are exact. The error of the third product, of its sum, and of the third step itself is
-- at most 3 u n * 3.2e-23 = 1.1e-38 n, and 2^-122 n = 1.9e-37 n.
-- For a large x, reduceLarge has a relative error below 2^-104, which 2^-100 covers with the sums
-- after it.
prim'sinCosPart :: Double -> (# Double, Double, Double, Double, Double #)
prim'sinCosPart !x
  | x < 3.0e4 =
      let !i = prim'floorInt (x * prim'sinInverse + 0.5)
          !n = prim'intToDouble i
      in prim'sinCosRest i n x 0.0 (n * prim'error122)
  | otherwise = case prim'reduceLarge x of
      (# q, h, l #) ->
        let !i = prim'floorInt (h * prim'sinInverse + 0.5)
        in prim'sinCosRest (i + 64 * q) (prim'intToDouble i) h l (prim'error100 * prim'absDouble h)

-- With r = rh + rl, at most pi / 256 = 0.0123, the sine is sh * cos r + ch * sin r. The numbers
-- cm = cos r - 1 and sm = sin r - r are at most 7.6e-5 and 3.1e-7.
--   times sh: the value of cm, with 3 roundings, its sum with rh * rl, the product, two sums, and
--   sl * cm, which is left out                    8 u * 7.6e-5 = 6.8e-20
--   times ch: the value of sm, with 5 roundings, its sum, the product, three sums, cl * sm, and
--   the part rl * r^2 / 2 of the sine            11 u * 3.1e-7 + u r^3 / 2 = 4.8e-22
-- The terms left out, r^10 / 10! and r^11 / 11!, are below 1.0e-25. The sine is at least 0.0122 or
-- sh is 0, and sh is at most twice the sine. So the relative error is at most
-- 2 * 6.8e-20 + 4.8e-22 / 0.0122 = 1.8e-19, and 2^-62 = 2.2e-19. The cosine is the same with sh
-- and ch exchanged. Of the two, one has an error of at most 8.0e-20, so the error of the tangent is
-- below 2.6e-19, and 2^-61 = 4.3e-19.
prim'sinCosRest :: Int -> Double -> Double -> Double -> Double -> (# Double, Double, Double, Double, Double #)
prim'sinCosRest !i !n !x !xl !err =
  case prim'twoSum (x - n * prim'sinStep1) (negate (n * prim'sinStep2)) of
    (# h, l #) -> case prim'quickSum h (l + (xl - n * prim'sinStep3)) of
      (# rh, rl #) -> case prim'tablePair prim'sinTable (prim'andInt i 63) of
        (# sh, sl #) -> case prim'tablePair prim'sinTable (64 - prim'andInt i 63) of
          (# ch, cl #) ->
            let !z = rh * rh
                !sm = rh * z * prim'sinPoly z
                !cm = z * prim'cosPoly z
            in
            case prim'twoProduct ch rh of
              (# ph, pl #) -> case prim'twoSum sh ph of
                (# a, b #) -> case prim'quickSum a (b + (pl + sl + cl * rh + ch * (rl + sm) + sh * (cm - rh * rl))) of
                  (# s1, s2 #) -> case prim'twoProduct sh rh of
                    (# qh, ql #) -> case prim'twoSum ch (negate qh) of
                      (# c, d #) -> case prim'quickSum c (d + (cl - ql - sl * rh - sh * (rl + sm) + ch * (cm - rh * rl))) of
                        (# c1, c2 #) ->
                          case prim'andInt (prim'shiftRInt i 6) 3 of
                            0 -> (# s1, s2, c1, c2, err #)
                            1 -> (# c1, c2, negate s1, negate s2, err #)
                            2 -> (# negate s1, negate s2, negate c1, negate c2, err #)
                            _ -> (# negate c1, negate c2, s1, s2, err #)

-- (q, h, l) for a large x: x is q * pi / 2 + h + l, except for multiples of 2 * pi. The product
-- of x and 320 bits of 2 / pi gives q and the part below the point.
prim'reduceLarge :: Double -> (# Int, Double, Double #)
prim'reduceLarge x = case prim'splitDouble x of
  (# m, e #) ->
    let !skip = if e > 2 then prim'shiftRInt (e - 2) 5 else 0
        !below = 32 * (skip + 10) - e
        !words = prim'timesTwoOverPi (prim'lshrWord m 27) (prim'andInt m 134217727) (skip + 9) skip 0
        !k = prim'shiftRInt below 5
        !r = prim'andInt below 31
        !(q : rest) = prim'takeWords r words (k + 1) []
    in case rest of
        f : _ | f >= 2147483648 ->
          case prim'joinWords 2.3283064365386963e-10 (map (\w -> 4294967295 - w) rest) of
            (# h, l #) -> case prim'pairMul (negate h) (negate l) prim'halfPiHigh prim'halfPiLow of
              (# a, b #) -> (# prim'andInt (q + 1) 3, a, b #)
        _ -> case prim'joinWords 2.3283064365386963e-10 rest of
            (# h, l #) -> case prim'pairMul h l prim'halfPiHigh prim'halfPiLow of
              (# a, b #) -> (# prim'andInt q 3, a, b #)

-- The words of (high * 2^27 + low) times the words i down to skip of 2 / pi, the least first.
prim'timesTwoOverPi :: Int -> Int -> Int -> Int -> Int -> [Int]
prim'timesTwoOverPi !high !low !i !skip !carry
  | i < skip = [prim'andInt carry 4294967295, prim'lshrWord carry 32, 0]
  | otherwise =
      let !w = prim'packedInt prim'twoOverPi (6 * i) 6 0
          !t = high * w
          !acc = carry + low * w + prim'shiftLInt (prim'andInt t 31) 27
          !word = prim'andInt acc 4294967295
      in word : prim'timesTwoOverPi high low (i - 1) skip (prim'lshrWord acc 32 + prim'lshrWord t 5)

-- The first n words of the number shifted right by r bits, the greatest first.
prim'takeWords :: Int -> [Int] -> Int -> [Int] -> [Int]
prim'takeWords !r (a : bs@(b : _)) !n acc | n > 0 =
  let !w = prim'andInt (prim'lshrWord (prim'orInt (prim'shiftLInt b 32) a) r) 4294967295
  in prim'takeWords r bs (n - 1) (w : acc)
prim'takeWords _ _ _ acc = acc

-- The first five words from the first that is not 0. unit is the value of a bit of the first one.
prim'joinWords :: Double -> [Int] -> (# Double, Double #)
prim'joinWords !unit (0 : ws) = prim'joinWords (unit * 2.3283064365386963e-10) ws
prim'joinWords !unit (w0 : w1 : w2 : w3 : w4 : _) =
  let !u1 = unit * 2.3283064365386963e-10
      !u2 = u1 * 2.3283064365386963e-10
      !u3 = u2 * 2.3283064365386963e-10
      !u4 = u3 * 2.3283064365386963e-10
  in
  case prim'quickSum (prim'intToDouble w0 * unit) (prim'intToDouble w1 * u1) of
    (# a, b #) -> case prim'quickSum (prim'intToDouble w2 * u2) (prim'intToDouble w3 * u3) of
      (# c, d #) -> case prim'quickSum a c of
        (# s, t #) ->
          prim'quickSum s (((t + b) + d) + prim'intToDouble w4 * u4)
prim'joinWords _ _ = (# 0.0, 0.0 #)

-- atan ((yh + yl) / (xh + xl)) for yh >= 0 and xh >= 0, not both 0.
--
-- z = zh + zl is at most 1 / 128, and w = z^3 / 3 - ... is at most 1.6e-7. It has 5 roundings, and
-- two sums follow: 7 u w = 1.25e-22. The cube of zh alone leaves out u z^3 = 5.3e-23, and the first
-- term left out is z^13 / 13 = 3.1e-29. The result is at least z, and at least 1 / 128 with a
-- table value, so the relative error is at most 1.8e-22 * 128 = 2.3e-20, and 2^-64 = 5.4e-20.
prim'atanPart :: Double -> Double -> Double -> Double -> (# Double, Double #)
prim'atanPart !yh !yl !xh !xl
  | yh > xh = case prim'atanBelow xh xl yh yl of
      (# a, b #) -> prim'pairAdd prim'halfPiHigh prim'halfPiLow (negate a) (negate b)
  | otherwise = prim'atanBelow yh yl xh xl

prim'atanBelow :: Double -> Double -> Double -> Double -> (# Double, Double #)
prim'atanBelow !yh !yl !xh !xl =
  let !i = prim'truncDouble (yh / xh * 64.0 + 0.5)
      !t = prim'intToDouble i / 64.0
  in if i == 0 then prim'atanRest i yh yl xh xl else
     case prim'twoProduct t xh of
       (# ph, pl #) -> case prim'twoProduct t yh of
         (# qh, ql #) -> case prim'pairAdd (yh - ph) yl (negate pl) (negate t * xl) of
           (# ah, al #) -> case prim'pairAdd xh xl qh (ql + t * yl) of
             (# bh, bl #) ->
               prim'atanRest i ah al bh bl

prim'atanRest :: Int -> Double -> Double -> Double -> Double -> (# Double, Double #)
prim'atanRest !i !yh !yl !xh !xl =
  case prim'pairDiv yh yl xh xl of
    (# zh, zl #) -> case prim'tablePair prim'atanTable i of
      (# th, tl #) -> case prim'twoSum th zh of
        (# a, b #) ->
          let !z = zh * zh
          in prim'quickSum a (b + (zl + tl + zh * z * prim'atanPoly z))

-- The other functions take their parts from the ones above:
--   sinh, x < 1     2 * sinh x = e + e / (1 + e) with e = expm1 x. The error of e is at most
--                   2.0e-20 * (1 + e), so the one of the sum is at most 2.0e-20 * 2 * cosh x, and
--                   2 * cosh x is at most 2 * sinh x + 2: below 2^-63 of the result, plus 2^-63.
--                   Below 0.0054 it is the relative error of e.
--   sinh, x >= 1    2.0e-20 * coth 1 = 2.7e-20, below 2^-64.
--   cosh            At most the relative error of exp, below 2^-65.
--   tanh            e / (e + 2) with e = expm1 (2 * x). The error is at most
--                   2 * 2.0e-20 * (1 + e) / (2 + e)^2 <= 1.0e-20, below 2^-65.
--   asin, acos      The one of atan. For x < 0, acos subtracts from pi and stays above pi / 2.
--   atan, x >= 2^60    pi / 2 leaves out at most 2^-60, below 2^-59.
--   asinh, acosh, atanh    The one of log1p. Above 2^60, log (2 * x) leaves out less than 2^-120.
--   x ** y          The error of log x is below 2^-65 of it, which gives 2^-65 * abs (y * log x),
--                   and exp adds 2^-65.
-- The bounds of the ADR are kept where they are greater than these.

-- The long computation. A result (v, s, e) is the number v * 2^(-s), and e bounds the error of v.

-- The nearest Double, from a computation with p bits below the point.
prim'long :: (Int -> (# Integer, Int, Integer #)) -> Double
prim'long f = prim'longFrom 256 f

prim'longFrom :: Int -> (Int -> (# Integer, Int, Integer #)) -> Double
prim'longFrom !p f = case f p of
  (# v, s, e #) ->
    let !low = prim'nearestDouble (v - e) (negate s)
        !high = prim'nearestDouble (v + e) (negate s)
    in if low == high then low else prim'longFrom (2 * p) f

-- The bound of the truncations of one series and of its constants.
prim'longError :: Integer
prim'longError = 1024

-- The floor of n * 2^k.
prim'shiftInteger :: Integer -> Int -> Integer
prim'shiftInteger n k
  | k >= 0 = prim'shiftLInteger n k
  | otherwise = prim'shiftRInteger n (negate k)

-- x as a fixed-point number with p bits below the point.
prim'fixed :: Double -> Int -> Integer
prim'fixed x p
  | x < 0.0 = negate (prim'fixed (negate x) p)
  | x == 0.0 = 0
  | otherwise = case prim'splitDouble x of (# m, e #) -> prim'shiftInteger (prim'intToInteger m) (e + p)

-- The square root of n >= 0, without its fraction, by the method of Newton from above.
prim'integerSqrt :: Integer -> Integer
prim'integerSqrt n
  | n < 2 = n
  | otherwise = go (prim'shiftLInteger 1 (prim'lshrWord (prim'integerBits n + 1) 1))
  where
    go !x =
      let !y = prim'shiftRInteger (x + prim'quotInteger n x) 1
      in if y >= x then x else go y

-- pi and ln 2 with p bits below the point.
prim'longPi, prim'longLn2 :: Int -> Integer
prim'longPi p
  | p <= 1344 = prim'shiftRInteger prim'piBits (1344 - p)
  | otherwise =
      let q = p + 20
          inverse n = let !s = prim'quotInteger (prim'shiftLInteger 1 q) n in go s s (n * n) 1
          go !t !s !square !k
            | t == 0 = s
            | otherwise =
                let !t' = negate (prim'quotInteger t square)
                    !k' = k + 2
                in go t' (s + prim'quotInteger t' k') square k'
      in prim'shiftRInteger (4 * (4 * inverse 5 - inverse 239)) 20
prim'longLn2 p
  | p <= 320 = prim'shiftRInteger prim'ln2Bits (320 - p)
  | otherwise = prim'shiftRInteger (2 * prim'atanhSeries (prim'quotInteger (prim'shiftLInteger 1 (p + 20)) 3) (p + 20)) 20

-- atanh s.
prim'atanhSeries :: Integer -> Int -> Integer
prim'atanhSeries !s !p = go s s 1
  where
    !square = prim'shiftRInteger (s * s) p
    go !t !r !k
      | abs t <= 1 = r
      | otherwise =
          let !t' = prim'shiftRInteger (t * square) p
              !k' = k + 2
          in go t' (r + prim'quotInteger t' k') k'

-- (e, k) with exp x = e * 2^(k - p).
prim'longExp :: Integer -> Int -> (# Integer, Int #)
prim'longExp !x !p =
  let !ln2 = prim'longLn2 (p + 16)
      !k = prim'floorDiv (prim'shiftLInteger x 17 + ln2) (2 * ln2)
      !r = prim'shiftRInteger (prim'shiftLInteger x 16 - k * ln2) 16
      !one = prim'shiftLInteger 1 p
      go !t !s !n
        | abs t <= 1 = s
        | otherwise =
            let !n' = n + 1
                !t' = prim'quotInteger (prim'shiftRInteger (t * r) p) n'
            in go t' (s + t') n'
      !e = go one one 0
  in (# e, prim'integerSmallVal k #)

prim'floorDiv :: Integer -> Integer -> Integer
prim'floorDiv n d =
  let !q = prim'quotInteger n d
  in if q * d > n then q - 1 else q

prim'longExpm1 :: Integer -> Int -> Integer
prim'longExpm1 x p = case prim'longExp x p of
  (# e, k #) -> prim'shiftInteger e k - prim'shiftLInteger 1 p

-- log (v * 2^(-s)).
prim'longLog :: Integer -> Int -> Int -> Integer
prim'longLog !v !s !p =
  let !q = p + 20
      !bits = prim'integerBits v
      !m0 = prim'shiftInteger v (q - bits)
      !one = prim'shiftLInteger 1 q
      !low = m0 * m0 < prim'shiftLInteger 1 (2 * q - 1)
      !m = if low then 2 * m0 else m0
      !k = bits - s - (if low then 1 else 0)
      !ratio = prim'quotInteger (prim'shiftLInteger (m - one) q) (m + one)
  in prim'shiftRInteger (2 * prim'atanhSeries ratio q + prim'intToInteger k * prim'longLn2 q) 20

-- atan (y / x) for y >= 0 and x >= 0, not both 0.
prim'longAtan :: Integer -> Integer -> Int -> Integer
prim'longAtan !y !x !p
  | y > x = prim'shiftRInteger (prim'longPi p) 1 - prim'longAtan x y p
  | otherwise =
      let !q = p + 20
          !one = prim'shiftLInteger 1 q
          half !t = prim'quotInteger (prim'shiftLInteger t q) (one + prim'integerSqrt (one * one + t * t))
          !t3 = half (half (half (prim'quotInteger (prim'shiftLInteger y q) x)))
          !square = prim'shiftRInteger (t3 * t3) q
          go !t !r !k !sign
            | t == 0 = r
            | otherwise =
                let !t' = prim'shiftRInteger (t * square) q
                    !k' = k + 2
                    !d = prim'quotInteger t' k'
                in go t' (if sign then r - d else r + d) k' (not sign)
      in prim'shiftRInteger (go t3 t3 1 True) 17

-- The sine and the cosine of x > 0.
prim'longSinCos :: Double -> Int -> (# Integer, Integer #)
prim'longSinCos !x !p =
  let !e = prim'exponentField x - 1022
      !q = p + (if e > 0 then e else 0) + 4
      !fx = prim'fixed x q
      !half = prim'shiftRInteger (prim'longPi (q + 1)) 2
      !n = prim'quotInteger (2 * fx + half) (2 * half)
      !r = prim'shiftRInteger (fx - n * half) (q - p)
      !square = prim'shiftRInteger (r * r) p
      go !t !s !k
        | abs t <= 1 = s
        | otherwise =
            let !t' = negate (prim'quotInteger (prim'shiftRInteger (t * square) p) ((k + 1) * (k + 2)))
            in go t' (s + t') (k + 2)
      !one = prim'shiftLInteger 1 p
      !s = go r r 1
      !c = go one one 0
      !quadrant = prim'integerSmallVal (n - prim'shiftLInteger (prim'shiftRInteger n 2) 2)
      !ns = negate s
      !nc = negate c
  in case quadrant of
      0 -> (# s, c #)
      1 -> (# c, ns #)
      2 -> (# ns, nc #)
      _ -> (# nc, s #)

-- The numerator and the shift of a finite x > 0: x = m * 2^(-s) with s >= 0.
prim'overPower :: Double -> (# Integer, Int #)
prim'overPower x = case prim'splitOdd x of
  (# m, e #)
    | e > 0 -> let !n = prim'shiftLInteger (prim'intToInteger m) e in (# n, 0 #)
    | otherwise -> let !n = prim'intToInteger m
                       !s = negate e
                   in (# n, s #)

-- The functions. Each one first gives the values that no computation can find.

prim'exp :: Double -> Double
prim'exp !x
  | prim'absDouble x < 5.551115123125783e-17 = 1.0
  | x > 746.0 = prim'infinity
  | x < -746.0 = 0.0
  | x /= x = x
  | prim'absDouble x > 700.0 = long
  | otherwise = case prim'expPart x 0.0 of
      (# h, l, k #) ->
        let !r = prim'certain h l (h * prim'error65)
        in if r == r then r * prim'pow2 k else long
  where
    long = prim'long (\p -> case prim'longExp (prim'fixed x p) p of (# e, k #) -> (# e, p - k, prim'longError #))

prim'expm1 :: Double -> Double
prim'expm1 !x
  | prim'absDouble x < 5.551115123125783e-17 = x
  | x > 746.0 = prim'infinity
  | x < -746.0 = -1.0
  | x /= x = x
  | prim'absDouble x > 700.0 = long
  | otherwise = case prim'expm1Part x of
      (# h, l #) ->
        let !a = prim'absDouble h * prim'error63
            !r = prim'certain h l (if prim'absDouble x >= 0.0054 then a + prim'error65 else a)
        in if r == r then r else long
  where
    long = prim'long go
    go p
      | x > 60.0 = case prim'longExp (prim'fixed x p) p of
          (# e, k #) -> (# e - prim'shiftRInteger (prim'shiftLInteger 1 p) k, p - k, prim'longError #)
      | otherwise =
          let !n = prim'truncDouble (x * 1.5) + 1
          in (# prim'longExpm1 (prim'fixed x p) p, p, prim'shiftLInteger prim'longError (if n > 0 then n else 0) #)

prim'log :: Double -> Double
prim'log !x
  | x > 0.0 =
      if x == prim'infinity then x else if x == 1.0 then 0.0 else
      case prim'logPart x 0.0 0 of
        (# h, l #) ->
          let !r = prim'certain h l (prim'absDouble h * prim'error64)
          in if r == r then r else
             case prim'overPower x of (# m, s #) -> prim'long (\p -> (# prim'longLog m s p, p, prim'longError #))
  | x == 0.0 = negate prim'infinity
  | x /= x = x
  | otherwise = prim'nan

prim'log1p :: Double -> Double
prim'log1p !x
  | prim'absDouble x < 5.551115123125783e-17 = x
  | x > -1.0 =
      if x == prim'infinity then x else
      case prim'log1pPart x 0.0 of
        (# h, l #) ->
          let !r = prim'certain h l (prim'absDouble h * prim'error63)
          in if r == r then r else
             case prim'overPower (prim'absDouble x) of
               (# m, s #) ->
                 let !one = prim'shiftLInteger 1 s
                     !v = if x < 0.0 then one - m else one + m
                 in prim'long (\p -> (# prim'longLog v s p, p, prim'longError #))
  | x == -1.0 = negate prim'infinity
  | x /= x = x
  | otherwise = prim'nan

prim'sin, prim'cos, prim'tan :: Double -> Double
prim'sin !x
  | x < 0.0 = negate (prim'sin (negate x))
  | x < 3.725290298461914e-9 = x
  | x == prim'infinity || x /= x = prim'nan
  | otherwise = case prim'sinCosPart x of
      (# h, l, _, _, err #) ->
        let !r = prim'certain h l (prim'absDouble h * prim'error62 + err)
        in if r == r then r else
           prim'long (\p -> case prim'longSinCos x p of (# s, _ #) -> (# s, p, prim'longError #))
prim'cos !x0
  | x < 7.450580596923828e-9 = 1.0
  | x == prim'infinity || x /= x = prim'nan
  | otherwise = case prim'sinCosPart x of
      (# _, _, h, l, err #) ->
        let !r = prim'certain h l (prim'absDouble h * prim'error62 + err)
        in if r == r then r else
           prim'long (\p -> case prim'longSinCos x p of (# _, c #) -> (# c, p, prim'longError #))
  where
    !x = prim'absDouble x0
prim'tan !x
  | x < 0.0 = negate (prim'tan (negate x))
  | x < 3.725290298461914e-9 = x
  | x == prim'infinity || x /= x = prim'nan
  | otherwise = case prim'sinCosPart x of
      (# sh, sl, ch, cl, err #) -> case prim'pairDiv sh sl ch cl of
        (# h, l #) ->
          let !t = sh / ch
              !r = prim'certain h l (prim'absDouble h * prim'error61 + err * (1.0 + t * t) * 2.0)
          in if r == r then r else prim'long go
  where
    go p = case prim'longSinCos x p of
      (# s, c #) ->
        let !q = prim'quotInteger (prim'shiftLInteger s p) c
            !e = prim'quotInteger (prim'shiftLInteger prim'longError p) (abs c) * (abs (prim'shiftRInteger q p) + 2) + 1
        in (# q, p, e #)

prim'atan :: Double -> Double
prim'atan !x
  | x < 0.0 = negate (prim'atan (negate x))
  | x < 3.725290298461914e-9 = x
  | x >= 1.152921504606847e18 = finish prim'halfPiHigh prim'halfPiLow prim'error59
  | x /= x = x
  | otherwise = case prim'atanPart x 0.0 1.0 0.0 of (# h, l #) -> finish h l (h * prim'error64)
  where
    finish h l e =
      let !r = prim'certain h l e
      in if r == r || x == prim'infinity then h + l else
         case prim'overPower x of
           (# m, s #) -> prim'long (\p -> (# prim'longAtan m (prim'shiftLInteger 1 s) p, p, prim'longError #))

prim'asin, prim'acos :: Double -> Double
prim'asin !x
  | x < 0.0 = negate (prim'asin (negate x))
  | x < 3.725290298461914e-9 = x
  | x <= 1.0 = case prim'besideOne x of
      (# oh, ol #) -> case prim'atanPart x 0.0 oh ol of
        (# h, l #) ->
          let !r = prim'certain h l (h * prim'error64)
          in if r == r then r else prim'long (\p -> case prim'longLegs x p of
               (# m, other #) -> (# prim'longAtan m other p, p, prim'longError #))
  | otherwise = prim'nan
prim'acos !x
  | a <= 1.0 =
      if x == 1.0 then 0.0 else
      case prim'besideOne x of
        (# oh, ol #) -> case prim'atanPart oh ol a 0.0 of
          (# h, l #) ->
            if x > 0.0 then finish h l else
            case prim'pairAdd (2.0 * prim'halfPiHigh) (2.0 * prim'halfPiLow) (negate h) (negate l) of
              (# h', l' #) -> finish h' l'
  | otherwise = prim'nan
  where
    !a = prim'absDouble x
    finish h l =
      let !r = prim'certain h l (h * prim'error63)
      in if r == r then r else prim'long go
    go p = case prim'longLegs a p of
      (# m, other #) ->
        let !v = prim'longAtan other m p
        in (# (if x > 0.0 then v else prim'longPi p - v), p, prim'longError #)

-- sqrt (1 - x^2).
prim'besideOne :: Double -> (# Double, Double #)
prim'besideOne x =
  case prim'twoSum 1.0 (negate x) of
    (# ah, al #) -> case prim'twoSum 1.0 x of
      (# bh, bl #) -> case prim'pairMul ah al bh bl of
        (# ph, pl #) ->
          prim'pairSqrt ph pl

-- Two numbers in the ratio of x and sqrt (1 - x^2).
prim'longLegs :: Double -> Int -> (# Integer, Integer #)
prim'longLegs x p
  | x == 0.0 = (# 0, 1 #)
  | otherwise = case prim'overPower x of
      (# m, s #) ->
        let !square = prim'shiftLInteger 1 (2 * s) - m * m
            !other = prim'integerSqrt (prim'shiftLInteger square (2 * p))
            !m' = prim'shiftLInteger m p
        in (# m', other #)

prim'sinh, prim'cosh, prim'tanh :: Double -> Double
prim'sinh !x
  | x < 0.0 = negate (prim'sinh (negate x))
  | x < 3.725290298461914e-9 = x
  | x > 746.0 = prim'infinity
  | x /= x = x
  | x > 700.0 = long
  | x < 1.0 =
      case prim'expm1Part x of
        (# eh, el #) -> case prim'pairAdd 1.0 0.0 eh el of
          (# dh, dl #) -> case prim'pairDiv eh el dh dl of
            (# qh, ql #) -> case prim'pairAdd eh el qh ql of
              (# h, l #) ->
                let !e = h * prim'error63
                in finish h l (if x >= 0.0054 then e + prim'error63 else e) (-1)
  | otherwise = case prim'expAndInverse x of
      (# eh, el, ih, il, k #) -> case prim'pairAdd eh el (negate ih) (negate il) of
        (# h, l #) -> finish h l (h * prim'error64) (k - 1)
  where
    finish h l e k =
      let !r = prim'certain h l e
      in if r == r then r * prim'pow2 k else long
    long = prim'long (\p -> case prim'longExpInverse x p of
      (# e, i, k #) -> (# e - i, p - k + 1, 2 * prim'longError #))
prim'cosh !x0
  | x < 7.450580596923828e-9 = 1.0
  | x > 746.0 = prim'infinity
  | x /= x = x
  | x > 700.0 = long
  | otherwise = case prim'expAndInverse x of
      (# eh, el, ih, il, k #) -> case prim'pairAdd eh el ih il of
        (# h, l #) ->
          let !r = prim'certain h l (h * prim'error65)
          in if r == r then r * prim'pow2 (k - 1) else long
  where
    !x = prim'absDouble x0
    long = prim'long (\p -> case prim'longExpInverse x p of
      (# e, i, k #) -> (# e + i, p - k + 1, 2 * prim'longError #))
prim'tanh !x
  | x < 0.0 = negate (prim'tanh (negate x))
  | x < 3.725290298461914e-9 = x
  | x > 22.0 = 1.0
  | x /= x = x
  | otherwise =
      case prim'expm1Part (2.0 * x) of
        (# eh, el #) -> case prim'pairAdd eh el 2.0 0.0 of
          (# dh, dl #) -> case prim'pairDiv eh el dh dl of
            (# h, l #) ->
              let !e = h * prim'error63
                  !r = prim'certain h l (if x >= 0.0027 then e + prim'error65 else e)
              in if r == r then r else prim'long (\p ->
                   let !v = prim'longExpm1 (prim'fixed (2.0 * x) p) p
                   in (# prim'quotInteger (prim'shiftLInteger v p) (v + prim'shiftLInteger 1 (p + 1)), p, 4 * prim'longError #))

-- exp x and exp (-x), both over 2^k.
prim'expAndInverse :: Double -> (# Double, Double, Double, Double, Int #)
prim'expAndInverse x = case prim'expPart x 0.0 of
  (# eh, el, k #) -> case prim'pairDiv 1.0 0.0 eh el of
    (# h, l #) ->
      let !p = prim'pow2 (negate k)
          !ih = h * p * p
          !il = l * p * p
      in (# eh, el, ih, il, k #)

prim'longExpInverse :: Double -> Int -> (# Integer, Integer, Int #)
prim'longExpInverse x p = case prim'longExp (prim'fixed x p) p of
  (# e, k #) ->
    let !i = prim'shiftInteger (prim'quotInteger (prim'shiftLInteger 1 (2 * p)) e) (-2 * k)
    in (# e, i, k #)

prim'asinh, prim'acosh, prim'atanh :: Double -> Double
prim'asinh !x
  | x < 0.0 = negate (prim'asinh (negate x))
  | x < 3.725290298461914e-9 = x
  | x == prim'infinity || x /= x = x
  | x > 1.152921504606847e18 = case prim'logPart x 0.0 1 of (# h, l #) -> finish h l
  | otherwise =
      case prim'twoProduct x x of
        (# qh, ql #) -> case prim'pairAdd 1.0 0.0 qh ql of
          (# ah, al #) -> case prim'pairSqrt ah al of
            (# rh, rl #) -> case prim'pairAdd 1.0 0.0 rh rl of
              (# bh, bl #) -> case prim'pairDiv qh ql bh bl of
                (# ch, cl #) -> case prim'pairAdd x 0.0 ch cl of
                  (# uh, ul #) -> case prim'log1pPart uh ul of
                    (# h, l #) ->
                      finish h l
  where
    finish h l =
      let !r = prim'certain h l (h * prim'error63)
      in if r == r then r else prim'long (prim'longHyperbola x True)
prim'acosh !x
  | x > 1.0 =
      if x == prim'infinity then x else
      if x > 1.152921504606847e18 then (case prim'logPart x 0.0 1 of (# h, l #) -> finish h l) else
      case prim'twoSum x (-1.0) of
        (# th, tl #) -> case prim'pairAdd th tl 2.0 0.0 of
          (# ah, al #) -> case prim'pairMul th tl ah al of
            (# bh, bl #) -> case prim'pairSqrt bh bl of
              (# rh, rl #) -> case prim'pairAdd th tl rh rl of
                (# uh, ul #) -> case prim'log1pPart uh ul of
                  (# h, l #) ->
                    finish h l
  | x == 1.0 = 0.0
  | otherwise = prim'nan
  where
    finish h l =
      let !r = prim'certain h l (h * prim'error63)
      in if r == r then r else prim'long (prim'longHyperbola x False)
prim'atanh !x
  | x < 0.0 = negate (prim'atanh (negate x))
  | x < 3.725290298461914e-9 = x
  | x < 1.0 =
      case prim'twoSum 1.0 (negate x) of
        (# ah, al #) -> case prim'pairDiv (2.0 * x) 0.0 ah al of
          (# uh, ul #) -> case prim'log1pPart uh ul of
            (# h, l #) ->
              let !r = prim'certain h l (h * prim'error63)
              in if r == r then 0.5 * r else
                 case prim'overPower x of
                   (# m, s #) ->
                     let !one = prim'shiftLInteger 1 s
                     in prim'long (\p ->
                          let !v = prim'quotInteger (prim'shiftLInteger (one + m) (p + 60)) (one - m)
                          in (# prim'longLog v (p + 60) p, p + 1, prim'longError #))
  | x == 1.0 = prim'infinity
  | otherwise = prim'nan

-- log (x + sqrt (x^2 + 1)), or with - 1 instead.
prim'longHyperbola :: Double -> Bool -> Int -> (# Integer, Int, Integer #)
prim'longHyperbola x plus p = case prim'overPower x of
  (# m, s #) ->
    let !one = prim'shiftLInteger 1 (2 * s)
        !square = if plus then m * m + one else m * m - one
        !v = prim'shiftLInteger m p + prim'integerSqrt (prim'shiftLInteger square (2 * p))
    in (# prim'longLog v (s + p) p, p, prim'longError #)

prim'power :: Double -> Double -> Double
prim'power !x !y
  | y == 0.0 || x == 1.0 = 1.0
  | x /= x || y /= y = prim'nan
  | x == 0.0 || a == prim'infinity =
      let !big = (x == 0.0) == (y < 0.0)
          !r = if big then prim'infinity else 0.0
      in if odd' && (x < 0.0 || isNegativeZero x) then negate r else r
  | prim'absDouble y == prim'infinity =
      if a == 1.0 then 1.0 else if (a > 1.0) == (y > 0.0) then prim'infinity else 0.0
  | x > 0.0 = prim'powerPositive x y
  | odd' = negate (prim'powerPositive a y)
  | prim'isWhole y = prim'powerPositive a y
  | otherwise = prim'nan
  where
    !a = prim'absDouble x
    !odd' = prim'isOdd y

prim'isWhole, prim'isOdd :: Double -> Bool
prim'isWhole y = prim'absDouble y >= 4503599627370496.0 || prim'intToDouble (prim'truncDouble y) == y
prim'isOdd y =
  prim'absDouble y < 9007199254740992.0 && prim'isWhole y && prim'andInt (prim'truncDouble y) 1 == 1

prim'powerPositive :: Double -> Double -> Double
prim'powerPositive !x !y =
  let !exact = prim'exactPower x y
  in if exact == exact then exact else case prim'logPart x 0.0 0 of
      (# h, l #) -> prim'powerFromLog x y h l

-- x ** y, where h + l is log x.
prim'powerFromLog :: Double -> Double -> Double -> Double -> Double
prim'powerFromLog !x !y !h !l
  | size > 746.0 = prim'infinity
  | size < -800.0 = 0.0
  | prim'absDouble size < 2.7755575615628914e-17 = 1.0
  | x < 2.2250738585072014e-308 || ay < 8.673617379884035e-19 || ay > 1.8446744073709552e19
      || prim'absDouble size >= 700.0 = long
  | otherwise =
      case prim'twoProduct h y of
        (# ph, pl #) -> case prim'quickSum ph (pl + l * y) of
          (# th, tl #) -> case prim'expPart th tl of
            (# eh, el, k #) ->
              let !r = prim'certain eh el (eh * (prim'error65 * (1.0 + prim'absDouble th)))
              in if r == r then r * prim'pow2 k else long
  where
    !size = h * y
    !ay = prim'absDouble y
    long = prim'long (prim'longPower x y)

prim'longPower :: Double -> Double -> Int -> (# Integer, Int, Integer #)
prim'longPower x y p =
  case prim'overPower x of
    (# m, s #) -> case prim'overPower (prim'absDouble y) of
      (# n, t #) ->
        let !e = prim'exponentField y - 1022
            !guard = if e > 0 then e else 0
            !size = prim'longLog m s (p + guard) * (if y < 0.0 then negate n else n)
        in case prim'longExp (prim'shiftRInteger size (guard + t)) p of
            (# v, k #) -> (# v, p - k, 4 * prim'longError #)

-- x ** y for x > 0 when it has at most 54 significant bits, and NaN otherwise. Only then may it
-- be halfway between two Doubles.
prim'exactPower :: Double -> Double -> Double
prim'exactPower !x !y =
  case prim'splitOdd x of
    (# m, e #) -> case prim'splitOdd (prim'absDouble y) of
      (# n, t #) ->
        prim'exactRoots m e n t (y < 0.0)

prim'exactRoots :: Int -> Int -> Int -> Int -> Bool -> Double
prim'exactRoots !m !e !n !t !inverse
  | t < 0 =
      let !r = prim'truncDouble (prim'sqrtDouble (prim'intToDouble m))
      in if r * r /= m || prim'andInt e 1 == 1 then prim'nan
         else prim'exactRoots r (prim'shiftRInt e 1) n (t + 1) inverse
  | m == 1 =
      if e == 0 then 1.0
      else if t > 12 || n > 4096 then (if (e < 0) == inverse then prim'infinity else 0.0)
      else let !k = e * prim'shiftLInt n t in prim'nearestDouble 1 (if inverse then negate k else k)
  | inverse || t > 6 || n > 54 = prim'nan
  | otherwise =
      let !a = prim'shiftLInt n t
      in if a > 54 then prim'nan else prim'smallPower m e a a 1

prim'smallPower :: Int -> Int -> Int -> Int -> Int -> Double
prim'smallPower !m !e !a !i !v
  | i == 0 = prim'nearestDouble (prim'intToInteger v) (e * a)
  | v > prim'quotInt 18014398509481983 m = prim'nan
  | otherwise = prim'smallPower m e a (i - 1) (v * m)

-- atan2 of the Haskell report, as GHC.Float writes it.
prim'atan2 :: RealFloat a => a -> a -> a
prim'atan2 y x
  | x > 0 = atan (y / x)
  | x == 0 && y > 0 = pi / 2
  | x < 0 && y > 0 = pi + atan (y / x)
  | (x <= 0 && y < 0) || (x < 0 && isNegativeZero y) || (isNegativeZero x && isNegativeZero y) =
      negate (prim'atan2 (negate y) x)
  | y == 0 && (x < 0 || isNegativeZero x) = pi
  | x == 0 && y == 0 = y
  | otherwise = x + y

-- Written by scripts/check-float-functions.py tables (ADR 0181).

-- 2^(i / 64), as 2 Doubles for each i.
prim'expTable :: Packed
prim'expTable =
  "C?p@@@@@@@@@@@@@@@@@@@C?pKIh~]xAaKqqdHMSVpa]C?pV[CSEXUtCrM\\~Jd][QeC?patTX]YoHCqaakyKlhS?\
  \C?pmUal~XdOCrXibyJwFDKC?px~prt}FbCq@Na\\gqWmSC?qDpGPDemQKrVqQ@yQIlzC?qPijnjRw`KrSK{~Z|SZ^\
  \C?q\\k`|_UE{KrAdDFyuxivC?qhuok[|muCrNVtq{RVcdC?quH\\qZKfjCr^@Vx@hfP|C?rAcnHXhsVCrMqwVARhRU\
  \C?rNGin]VHxCrYlGzvqpUsC?rZtUexgs]CrBoSNYPNgYC?rgiwuG}{aCrFDnbokQIUC?rthVfy@LKCrP@d]TvtGU\
  \C?sAoxJL[\\UCrF}FkRLXKdC?sO@brYA[?CrSIrFDMeffC?s\\Z\\wNjgKKrVNnj?PnkbC?si}ltyY?wKquyC[VX_Wc\
  \C?swjYLDcPbCrJv`dQ|Iz|C?tE`ha}rxjKq^|vd\\LIIxC?tS`a`XXdmCqHfwhD{xCPC?tajJupSsPCqspZNvdFKp\
  \C?to}kUMbhgCq}Py^o{DKbC?t~[IvgRrgKrTlpgRVU_cC?uMBmVgT~BKr@^kx]lSrmC?u[t\\vmR_ZCrYnrpAGYNm\
  \C?ujp_]REPiCrVLdpEQd^mC?uyv|UkREHCr[iodp`NY^C?vIGzpNeVEKrS`|E~PKRWC?vXcbBURHeKr[m`fGVQpt\
  \C?vhIyf_soMKr[wSPSlfQVC?vw{H|YQhoKqkocihOHbkC?wGwWh{E}tKrA[d^FbGjYC?wW~mVPf_IKrPIEeWLVwS\
  \C?whQQszpFGKrDEW_nAIdoC?wxoLvstybCqpWPJzEWe~C?xIXfYSLxSKr]SAwTESKXC?xZMf[QIKmKr_qob[uOZz\
  \C?xkNUBJjC[CrVz_EVadlgC?x|ZzYEW\\vCrEsANbxy]lC?yMs^ps\\WeKqgW|^AmWz|C?y_XJ_wdyPKr]FEm|FxWQ\
  \C?yqIFBh?BPCq|_DZp\\_J~C?zCFY{W^UeKrSVTe]GMTsC?zUPNrObU]Kr]Kv{[cTGaC?zgfmU^_v?CrP~ldN}?tq\
  \C?zzI~YVmNmCrWh\\ttW\\rAC?{LzJxSqW{Kqb`ExpaM\\HC?{_w[r~uyGKquVD}~UJp{C?{sAzPR|GRCrBO]AzKYzD\
  \C?|FYo]aUJ\\CrADFVITDc]C?|Y?DnU}EKCrRbDw?RCrmC?|mrC\\{yAiCqu@|oQzTg[C?}AruJAxe|Kr\\oC]C^Wj\\\
  \C?}VAc\\~zRGCrB{PKWVs\\GC?}j^XCvsJECr\\HpAi[[TrC?}?I\\s^ym_KrQi\\uOFDm\\C?~TB{gbs?vCrCghf@j\\rO\
  \C?~iJ~biICZKr^gBLWgBbSC?~~aonXUhgCr]q?RFiKZpC??TGY[[dU@CrYt~DmvJFKC??i|FAgiCXCrGREOsiYL^"#

-- sin (i * pi / 128), as 2 Doubles for each i.
prim'sinTable :: Packed
prim'sinTable =
  "@@@@@@@@@@@@@@@@@@@@@@C~YHUWwhvY~Ko{GVLIF`DpC~iGvWqC]`TKpiDktMUijPC~ruRBRsagvKqIhHbhovll\
  \C~yEzZ|J[PlKp~IqcR[mZHC~?UdyVjWLNCqJIpQrfnUmC?BrAAncfDzCqQL@BhfaG`C?ExaQDbs?FCqeL_}wg]kF\
  \C?H~K`|ZZXKKqb[Qfy?xvBC?LBxIj_d}cKpZ|TN^TaduC?OF_e{HU|[KqdK^{qGZKDC?QD]Ibl_YwCqxILHJmzjZ\
  \C?Re@XnuY|FKquthvbqFDmC?TDurTEvXACqprWqJ~bTXC?Ucyiujq?]Kp^?\\CUcOX`C?WBHTp~dV_KqtRqg`adq]\
  \C?X_^JfkjecKqgKNwSuZXPC?Y{weCjNvJCqfvhDiB}nkC?[WQ@IxUs@CqelvKKetFCC?\\qfzYL\\Q^CqVaPyYpw~O\
  \C?^JutxAoX{Cq^CXd]OFaAC?_bzS[~IjzKpr{A?AmwZxC?`\\x^YHo?nKrJV`ECQtAlC?aGkMTFtlcKrN|cmij~Sq\
  \C?aqslykfcHCrKI]tf_vX@C?b[PULwQK_KrEvgP~|w\\LC?cC?_|xW@uKqn?LXf}tioC?ck?hiHEByCq~ObWceTed\
  \C?dSOLeBQwVCqhAvhl?\\ZsC?dylj{x~WiCqcpiOmskLgC?e_VdtcNr`KrGUrBYJ?nrC?fDK]UGRs_KqrT[MR?rhw\
  \C?fhIyf_soMKrKwSPSlfQVC?gKP`w{?~VCr@uN|OGYE\\C?gm]|bZj~oKqp}S^lwpkWC?hNpxK?y]nKqv}BCxzcQu\
  \C?hoHAkEQ]AKrBq^DntSMmC?iNbIIdfO{CrCuAfiHM|KC?il~AG|x]AKrCCnJF\\RQtC?jJZ^`Qb^BKqqJKlAW_Eu\
  \C?jfvXiCjFcCpy}cChmmkHC?kBPiXEPH@KrIImhpC?sNC?k\\hMEFVx~KrKqi|rSfuaC?ku|Bl[yTjKrHIZ\\rkG@J\
  \C?lNKKq`KvqKqvxKEu_HtGC?leTlaMAGuKqR~wX^eFXCC?l{WktOL]sKq^^vnujubnC?mPSSQS\\dzKrD{uJUtekr\
  \C?mdFoOLhuFCqtU~XPHqkBC?mvqNvsLH|CrHOC_FDGvsC?nHRDD}h[eKr@EL]lDfTgC?nXhclRNDRKqaZu[raG]T\
  \C?ngtEVqbwZCrGXKGbx?`^C?nutCgZDecCq~`l^Q}YsBC?oBg{{dcCWCquKGk\\ZtfIC?oNONlYNVIKq}^z~uGwKf\
  \C?oXi_O}urpCquXa\\jMa?SC?oavSz\\TniCqzleYwc?rvC?oiuU?BJTWKrGhJcJDu\\_C?opfQpxY?SCrA{HYh{Jsn\
  \C?ovHvctRTfKrH__XwbAGGC?oz\\vm@X`zCqeH^sPqgxuC?o}bGc^Vu~KqlU{pnIJhUC?o?Xa`aLtMKrAMTuEUnSK\
  \C?p@@@@@@@@@@@@@@@@@@@"#

-- atan (i / 64), as 2 Doubles for each i.
prim'atanTable :: Packed
prim'atanTable =
  "@@@@@@@@@@@@@@@@@@@@@@C~O?uU[nwJ[KpbHLN]S_}PC~_?UV{jWXeKpu{DLTQIDlC~g~xFDLMhjKpH[ocweODE\
  \C~o}UnwKOwjKp|dtvFtc|]C~s}Y|N_EV]CqZqLxhW_aGC~w{a`f@oDOKq\\~vULCCvXC~{xyz~[p_CCq_^x|ihEfG\
  \C~?u[jZkB}nKqLtwZF]`pWC?Ax_k{AC\\gKqKREdTvl~LC?Cun{hqfIlCqfFclLzR`[C?ErXD^OlIjKqPUJll@P|}\
  \C?GnWmKselBCqSQ{Bt~HGJC?Iijci[HXfCqL}`GgmCRNC?KdM]RdfBbCpa^qCRxNVkC?M]}W_HE\\vCqlYHtUMEe~\
  \C?OVwWyKHC]Cqhjvx|}z~}C?Pg\\VWvFMbCqvKd\\yCKaeC?Qb?VcB?ExCqcCJQtbqoyC?R^C\\`U~}FKqp]|wS[_rA\
  \C?SXg\\wA~oLKqiXzUDmgKXC?TRjPvpj|JKquu^P|U[NzC?ULJvYT\\uJKqbUfR@bDBBC?VEHPCB\\?bKqz\\e\\U\\Q|@\
  \C?V}aeAyM{qKq|Xzkf}ndXC?WuVAKX{OwCqvgHa\\JrRZC?XldtyRaleCq{[Pnc]H~hC?YcMUESVlXCqyylfH?Piw\
  \C?ZYN{CsBO}KqrS^p[TK_?C?[NiD]ieqlCqzxX^qreA@C?\\C[SISlgpKq|p\\ypdtptC?\\weMCKAMQKqzKOiDFOFm\
  \C?]kF\\EX[mOCqzJw|bKvWbC?^]~m?EuhtCqpySwAosPuC?_PMtKUAPXKqjNYK\\NBhcC?`@yqspZPLKrKLleIr]VS\
  \C?`YWzTvsCPKq}Vte_XtgfC?`qaQ[VtOZCqY]OhSmTAOC?aIUv[~}JiKqRoZ{apNxuC?a`ujHogpSCrLXasl@LLA\
  \C?ax@nkwoztKqYJM|h^fZOC?bNwGbsIyjCqlPar_NBINC?beXyYLHxqKqpggNpqlBGC?b{fJDAloJCrLWUz_|L~M\
  \C?cQ_@\\sc^{CrA@aDwqqDBC?cgCd\\uA\\ZKrBLDLqvK}FC?c|S~xgi[tCq~sxmIIdSpC?dQPY[^UmVKq?]m@VOwgH\
  \C?dex~cIi{aCqrPYjG|jQXC?dzMy[mnpDCrDhsv~lwelC?eNOU{bPX_KrAnwRkveHLC?ea}`_\\r~{Kquy\\gXqZeP\
  \C?euXfGEilXCq`@hyKq^_JC?fH`tQWWnNKqbmxTuCncAC?f[VXyH~BGKqvzf?kzKnzC?fmybRBsvYKrJ`CaabLTN\
  \C?g@J_E^DXtKqxpttejm{vC?gRI^OnhxOCqGljXVVHRaC?gcvn}WSE^CrDAjBI`C]@C?guR`hgzBSCrEXHH^Ksji\
  \C?hF]BwEXiMKq{}vHit{dWC?hWVeW[LKECqfmfy?rKcCC?hg?W?U?GxKrEVyi^Ewh[C?hxWjigLA^Kq~pXJkAB}a\
  \C?iH_mTQBtXCrAibXsEEpG"#

-- A number r near 128 / (i + 90.5), and - log r, as 3 Doubles for each i.
prim'logTable :: Packed
prim'logTable =
  "C?vh@@@@@@@K?VKHKrn\\^UKqgmz~QTpCeC?vX@@@@@@@K?U]g\\WQUilKquIjvr`vXLC?vH@@@@@@@K?Toe~U]wba\
  \CqbV[M[AHD}C?uz@@@@@@@K?TFyP\\s`onKqv?lF|@w[vC?ul@@@@@@@K?S]rYbo}a[CqKUbgXDWwgC?u\\@@@@@@@\
  \K?RnS@znIteCqxekW}aRkTC?uN@@@@@@@K?RDRUYaaXLCqx]Euj||TKC?u@@@@@@@@K?QYurkjzXNKplyczkbC\\W\
  \C?tr@@@@@@@K?Pn|s[CRR}CqjYgQFPIR@C?tf@@@@@@@K?PItwA[BLoKqnb\\~CWB^@C?tX@@@@@@@K?N|JwKwEdv\
  \Kqdac^UC\\HMC?tL@@@@@@@K?Mp[r`j~q}KqhMLTYfK[|C?s~@@@@@@@K?LWKiTNnPeCqfHSRzlCcXC?sr@@@@@@@\
  \K?KIy_nQcHLCqaT`v`EQswC?sf@@@@@@@K?I{xOR]ihtCqV}g|yo?NeC?sZ@@@@@@@K?HmF~BHvI[Kq_HPK]_IKl\
  \C?sN@@@@@@@K?G]dpRcrDgKqbPMGgctSNC?sD@@@@@@@K?FZluB\\juQCqPd@yNGjbrC?rx@@@@@@@K?EInWch[Px\
  \CqgQo~JQptzC?rn@@@@@@@K?DEhJ?\\go@CqAp`_aIrX[C?rb@@@@@@@K?BsJCu}_IQCqnLcW~H?@VC?rX@@@@@@@\
  \K?AmrkUKv^`KqT`pHt\\lutC?rN@@@@@@@K?@guX^yqgCKq_T]TErpmvC?rB@@@@@@@K~~fKUIYqQgKq]HgECiZfX\
  \C?qx@@@@@@@K~|WeROV|]CKpuua_o`VFqC?qn@@@@@@@K~zGoGXAasTKpw[_e{rq]?C?qf@@@@@@@K~xSobXzB`j\
  \KqI[\\mDFyHgC?q\\@@@@@@@K~vAebiMuCDCqSbDVNpamjC?qR@@@@@@@K~snGVXl[[nCpeeJrcDi^cC?qH@@@@@@@\
  \K~qYS[nhwkaCpwgZOhpbsZC?q@@@@@@@@K~oBcC@DVJfKqHWsI\\V{kMC?pv@@@@@@@K~jS~g?h}HuCpR`PBddvZt\
  \C?pn@@@@@@@K~f_ySpeKvXKp?OgyNukKVC?pf@@@@@@@K~bi~pbENasKphaVz\\@^[]C?p\\@@@@@@@K~[g|@gkyFX\
  \Copkfdbg\\ahC?pT@@@@@@@K~SsjQCQjUuCpPrujPJsh\\C?pL@@@@@@@K~GwD]_`PiwCpQ[WZGt}|aC?p@@@@@@@@\
  \@@@@@@@@@@@@@@@@@@@@@@C?p@@@@@@@@@@@@@@@@@@@@@@@@@@@@@@C?oh@@@@@@@C~HIDbcbJJjCpPRqXS_pf`\
  \C?oX@@@@@@@C~TLjdef@sAKpxsZ|y@DFRC?oH@@@@@@@C~\\X}KlEJkrKp|xCBfakvFC?n|@@@@@@@C~aR^Od@EjM\
  \KpeMHKQ~]_WC?nl@@@@@@@C~e\\UqL@|{oKpkoxclTAmVC?n\\@@@@@@@C~ihX^u\\}y|KqGIvIlakNkC?nP@@@@@@@\
  \C~lrwOMw[KLKqNROlE@N?TC?n@@@@@@@@C~paYbugchGKq]upBY@k|rC?mt@@@@@@@C~rHGm\\^ER^Kq\\pOoNDDzj\
  \C?md@@@@@@@C~tRExCv}~mCqQncRZk[qnC?mX@@@@@@@C~uzUiMeyGKCq_NGQ\\WDTJC?mH@@@@@@@C~xFWxoPNOp\
  \Cp{grw?onuCC?l|@@@@@@@C~ypLLmSRUHCqOlKx|sATrC?lp@@@@@@@C~{ZlbMkUl\\Kq@AW{mGJV_C?ld@@@@@@@\
  \C~}Ey^HHYMdCqIvo__]jtjC?lX@@@@@@@C~~qsfCBaD`KqJJ?fQ^@t?C?lH@@@@@@@C?@aYbugchGKqmupBY@k|r\
  \C?k|@@@@@@@C?AXL`BRr^qKqbuV?vGBo{C?kp@@@@@@@C?BOWDjR\\HBKqfxxEaAQuiC?kd@@@@@@@C?CFyeMNd~E\
  \Kq\\QqZ}?@sIC?kX@@@@@@@C?C~tVefRcLKqma~ZcUMAVC?kL@@@@@@@C?DwGnI^|GHKqiI}Qx@|WtC?kD@@@@@@@\
  \C?E\\wsI@Xs]Cqd}M\\P?lNNC?jx@@@@@@@C?FUtz~cALzKp}MOCtXaomC?jl@@@@@@@C?GOKdGS}EMKqeHZ@@mL|A\
  \C?j`@@@@@@@C?HH|EeTZOBKqaHrsgB~^AC?jT@@@@@@@C?ICFvy?KsYCq`UD\\yPZvYC?jL@@@@@@@C?IjG^Mzzhx\
  \CqoQ}?X\\_a?C?j@@@@@@@@C?Jd~t|bmgcCqkroj]zWHCC?it@@@@@@@C?K`Q\\pnBORCpzCn\\uv_ClC?il@@@@@@@\
  \C?LHBbkE?ftCqoDZhxTzWqC?i`@@@@@@@C?MDC_rYUy{CqfAbddIGFbC?iX@@@@@@@C?MlSvpuHe@CqZhQuI~Vry\
  \C?iL@@@@@@@C?NiDR_AJkuKqmLyFZnTAtC?iD@@@@@@@C?OQtlSS_HiKqR_G_^uvjmC?hx@@@@@@@C?PGjyVIlZQ\
  \KqA`iB}JSKbC?hp@@@@@@@C?P\\Sa`SUabCq|vq[mSiDxC?hh@@@@@@@C?PqBugXVKcCqQXl^]WQGnC?h\\@@@@@@@\
  \C?QPV_oMg^CCp^BSZkuOinC?hT@@@@@@@C?QeVt{f|KzCqwn]ZMTJE]C?hL@@@@@@@C?Qz^EgbIgtCquDlMtfayN\
  \C?h@@@@@@@@C?RZVHQMMnRCq~Cok]g[@kC?gx@@@@@@@C?RooA|wIMTKqxKZu?vFBHC?gp@@@@@@@C?SEOGatusd\
  \KqsuidIy\\O\\C?gh@@@@@@@C?SZv]voaDWKqSIOCh`xVNC?g`@@@@@@@C?SpeIwLsFDKqrkR_eBh{FC?gT@@@@@@@\
  \C?TQYG`Ty}IKqrlRTd^p~eC?gL@@@@@@@C?TgZ_soLP_KqiedhVcLkJC?gD@@@@@@@C?T}c_kni`PKqucKLRRyIE\
  \C?f|@@@@@@@C?UStL[^~FiKqzkOv{vkdTC?ft@@@@@@@C?UjLk[om~aKq^[Bo_l~@wC?fl@@@@@@@C?V@mBJ|IGl\
  \KqVzIHLB[\\?C?fd@@@@@@@C?VWUVMSN@KKqwXEiGRD`J"#

-- The words of 32 bits of 2 / pi, below the point.
prim'twoOverPi :: Packed
prim'twoOverPi =
  "Bb~XMnANQATiC|Iu_QCuMMw@C[XiVY@|PyAAC~TVNkC^n|UaBwIFxzABS]K`@FRR{j@ItYH\\C~G^l\\BqJZ\\~Ch`c\
  \Wu@nntRDCigG@fBtWwyA@yd]XyBCTsgtB\\aE~KB}~R`{@_~I_?C^AY`OCoKqFKAZBft_AmMg{O@grpfwAOQc}fB^\
  \W~hmAuI{kGCky_E{@}AsgwBJTiKjAk~u~q@_cUtHAV@sAFC|^vnkCps{p`BZ}CX]BixyEa"#

prim'expPoly :: Double -> Double
prim'expPoly !z = 0.5 + z * (0.16666666666666666 + z * (0.041666666666666664 + z * (0.008333333333333333 + z * (0.001388888888888889 + z * (0.0001984126984126984)))))

prim'expm1Poly :: Double -> Double
prim'expm1Poly !z = 0.16666666666666666 + z * (0.041666666666666664 + z * (0.008333333333333333 + z * (0.001388888888888889 + z * (0.0001984126984126984 + z * (2.48015873015873e-5)))))

prim'logPoly :: Double -> Double
prim'logPoly !z = 0.3333333333333333 + z * ((-0.25) + z * (0.2 + z * ((-0.16666666666666666) + z * (0.14285714285714285 + z * ((-0.125) + z * (0.1111111111111111 + z * ((-0.1))))))))

prim'sinPoly :: Double -> Double
prim'sinPoly !z = (-0.16666666666666666) + z * (0.008333333333333333 + z * ((-0.0001984126984126984) + z * (2.7557319223985893e-6)))

prim'cosPoly :: Double -> Double
prim'cosPoly !z = (-0.5) + z * (0.041666666666666664 + z * ((-0.001388888888888889) + z * (2.48015873015873e-5)))

prim'atanPoly :: Double -> Double
prim'atanPoly !z = (-0.3333333333333333) + z * (0.2 + z * ((-0.14285714285714285) + z * (0.1111111111111111 + z * ((-0.09090909090909091)))))

prim'expStep1 :: Double
prim'expStep1 = 0.010830424696223417

prim'expStep2 :: Double
prim'expStep2 = 2.572804622327669e-14

prim'expInverse :: Double
prim'expInverse = 92.33248261689366

prim'ln2High :: Double
prim'ln2High = 0.6931471805598903

prim'ln2Low :: Double
prim'ln2Low = 5.497923018708371e-14

prim'sinStep1 :: Double
prim'sinStep1 = 0.024543692605220713

prim'sinStep2 :: Double
prim'sinStep2 = 9.495469541099947e-13

prim'sinStep3 :: Double
prim'sinStep3 = 3.159791013743673e-23

prim'sinInverse :: Double
prim'sinInverse = 40.74366543152521

prim'halfPiHigh :: Double
prim'halfPiHigh = 1.5707963267948966

prim'halfPiLow :: Double
prim'halfPiLow = 6.123233995736766e-17

prim'error59 :: Double
prim'error59 = 1.734723475976807e-18

prim'error61 :: Double
prim'error61 = 4.336808689942018e-19

prim'error62 :: Double
prim'error62 = 2.168404344971009e-19

prim'error63 :: Double
prim'error63 = 1.0842021724855044e-19

prim'error64 :: Double
prim'error64 = 5.421010862427522e-20

prim'error65 :: Double
prim'error65 = 2.710505431213761e-20

prim'error100 :: Double
prim'error100 = 7.888609052210118e-31

prim'error122 :: Double
prim'error122 = 1.88079096131566e-37

-- pi * 2^1344 and ln 2 * 2^320, within a few units.
prim'piBits, prim'ln2Bits :: Integer
prim'piBits = 1206324213383939840696634116286651848215022345688702202376703220819767595268758684156585649967149558867832323082704241817889652255773754136693280112885318651030753694189591781734890848659469128031880703048430441823841360221592277583113316471926870348450310552557873337944102108547653240345554066092170635375836863873409065872218117596698325684231746958399421338137312656819286876349290050405823060640948243
prim'ln2Bits = 1480553391661173448385607439722553250922680800745876974795605978609098082859138712941075737848984

-- The end of the tables.

-- Double ----------------------------------------------------------------------------

-- `show` of a Double as GHC writes it: the shortest digits that read back as the same
-- number, in positional notation for 0.1 <= x < 10^7 and in scientific notation otherwise.
prim'showDouble :: Double -> String
prim'showDouble x = prim'showFloating 53 (-1074) x

-- `show` of a Float: the shortest digits that read back as the same binary32 number.
prim'showFloat :: Float -> String
prim'showFloat x = prim'showFloating 24 (-149) (prim'floatToDouble x)

-- `show` of a number of the binary format with p digits in the significand and the least
-- exponent minE of the last digit.
prim'showFloating :: Int -> Int -> Double -> String
prim'showFloating p minE !x
  | x /= x = "NaN"
  | x == prim'infinity = "Infinity"
  | prim'doubleToBits x < 0 = '-' : prim'showFloating p minE (negate x)
  | otherwise = case prim'decodeDouble x of
      (m, e) -> case prim'decimalDigits p minE (prim'shiftRInteger m (53 - p)) (e + 53 - p) of
        (is, k) -> prim'showShortest (map (\d -> prim'chr (d + 48)) is) k

prim'showShortest :: String -> Int -> String
prim'showShortest ds e
  | e < 0 || e > 7 = prim'showExponent ds e
  | otherwise = prim'showPositional ds e

prim'showExponent :: String -> Int -> String
prim'showExponent ds e = case ds of
  "0" -> "0.0e0"
  [d] -> d : ".0e" ++ prim'showInt (e - 1)
  d:rest -> d : '.' : rest ++ "e" ++ prim'showInt (e - 1)
  [] -> ""

prim'showPositional :: String -> Int -> String
prim'showPositional ds e
  | e <= 0 = "0." ++ replicate (negate e) '0' ++ ds
  | otherwise = go e ds
  where
    go 0 rest = '.' : (if null rest then "0" else rest)
    go n [] = '0' : go (n - 1) []
    go n (d:rest) = d : go (n - 1) rest

-- The shortest digits of f0 * 2^e0 in the base, and the place of the point before them, as
-- floatToDigits of GHC.Float finds them (after Burger and Dybvig). f0 has p digits unless it is
-- 0. The place is at least guess. The caller finds the guess, so that `show` does not need `log`.
prim'floatToDigits :: Integer -> Int -> Int -> Int -> Integer -> Int -> ([Int], Int)
prim'floatToDigits !base !guess !p !minE !f0 !e0
  | f0 == 0 = ([0], 0)
  | otherwise = case start of
      (# r, s, up, down #) ->
        let !k = prim'digitsFixup base r s up guess
        in if k >= 0 then (prim'digitsFrom base r (s * base ^ k) up down, k)
           else let !b = base ^ negate k
                in (prim'digitsFrom base (r * b) s (up * b) (down * b), k)
  where
    !n = if minE > e0 then minE - e0 else 0
    !f = prim'shiftRInteger f0 n
    !e = e0 + n
    !least = f == prim'shiftLInteger 1 (p - 1)
    start
      | e >= 0 =
          let !be = prim'shiftLInteger 1 e
          in if least then (# prim'shiftLInteger f (e + 2), 4, 2 * be, be #)
             else (# prim'shiftLInteger f (e + 1), 2, be, be #)
      | e > minE && least = (# 4 * f, prim'shiftLInteger 1 (2 - e), 2, 1 #)
      | otherwise = (# 2 * f, prim'shiftLInteger 1 (1 - e), 1, 1 #)

-- The decimal digits, with the estimate of GHC.
prim'decimalDigits :: Int -> Int -> Integer -> Int -> ([Int], Int)
prim'decimalDigits !p !minE !f0 !e0 =
  let !size = p - 1 + e0
      !q = prim'quotInt (size * 8651) 28738
  in prim'floatToDigits 10 (if size >= 0 then q + 1 else q) p minE f0 e0

prim'digitsFixup :: Integer -> Integer -> Integer -> Integer -> Int -> Int
prim'digitsFixup !base !r !s !up !k
  | k >= 0 = if r + up <= s * base ^ k then k else prim'digitsFixup base r s up (k + 1)
  | (r + up) * base ^ negate k <= s = k
  | otherwise = prim'digitsFixup base r s up (k + 1)

prim'digitsFrom :: Integer -> Integer -> Integer -> Integer -> Integer -> [Int]
prim'digitsFrom !base !r !s !up !down =
  let !n = r * base
      !d = prim'quotInteger n s
      !r' = n - d * s
      !up' = up * base
      !down' = down * base
      !low = r' < down'
      !high = r' + up' > s
      !digit = prim'integerToIntWrap d
  in if low then [if high && 2 * r' >= s then digit + 1 else digit]
     else if high then [digit + 1]
     else digit : prim'digitsFrom base r' s up' down'

-- The fields of an unboxed type in a derived instance (ADR 0204). The type of the argument is
-- one of GHC.Exts, which the Prelude cannot name.
prim'showsIntHash, prim'showsWordHash, prim'showsCharHash, prim'showsDoubleHash, prim'showsFloatHash :: a -> ShowS
prim'showsIntHash x s = shows (prim'unsafeCoerce x :: Int) ('#' : s)
prim'showsWordHash x s = shows (prim'unsafeCoerce x :: Word) ('#' : '#' : s)
prim'showsCharHash x s = shows (prim'unsafeCoerce x :: Char) ('#' : s)
prim'showsDoubleHash x s = shows (prim'unsafeCoerce x :: Double) ('#' : '#' : s)
prim'showsFloatHash x s = shows (prim'unsafeCoerce x :: Float) ('#' : s)
