-- The Prelude of mimoid-hs (ADR 0049).
--
-- A type signature without a binding declares a builtin: the lowering implements the
-- name. Names starting with prim' are the reserved builtins that call operations of
-- the intermediate representation.
module Prelude where

data Bool = False | True
data Maybe a = Nothing | Just a
data Either a b = Left a | Right b
data Ordering = LT | EQ | GT
data Int
data Double
data Char
data IO a

type Integer = Int
type Float = Double
type Word = Int
type Rational = Double
type String = [Char]
type ShowS = String -> String
type FilePath = String

-- Reserved builtins ----------------------------------------------------------

prim'addInt, prim'subInt, prim'mulInt, prim'quotInt, prim'remInt, prim'divInt, prim'modInt :: Int -> Int -> Int
prim'negInt, prim'absInt, prim'signumInt :: Int -> Int
prim'eqInt, prim'neInt, prim'ltInt, prim'leInt, prim'gtInt, prim'geInt :: Int -> Int -> Bool
prim'showInt :: Int -> String
prim'addDouble, prim'subDouble, prim'mulDouble, prim'divDouble :: Double -> Double -> Double
prim'negDouble, prim'absDouble :: Double -> Double
prim'eqDouble, prim'neDouble, prim'ltDouble, prim'leDouble, prim'gtDouble, prim'geDouble :: Double -> Double -> Bool
prim'intToDouble :: Int -> Double
prim'showDouble :: Double -> String
prim'eqChar, prim'neChar, prim'ltChar, prim'leChar, prim'gtChar, prim'geChar :: Char -> Char -> Bool
prim'ord :: Char -> Int
prim'chr :: Int -> Char
prim'ioPure :: a -> IO a
prim'ioBind :: IO a -> (a -> IO b) -> IO b
prim'ioThen :: IO a -> IO b -> IO b
prim'error :: String -> a
prim'seq :: a -> b -> b

-- Builtins of the lowering -----------------------------------------------------

putStrLn :: String -> IO ()
(.) :: (b -> c) -> (a -> b) -> a -> c
($) :: (a -> b) -> a -> b
(++) :: [a] -> [a] -> [a]
(!!) :: [a] -> Int -> a
(&&), (||) :: Bool -> Bool -> Bool
not :: Bool -> Bool
otherwise :: Bool
fst :: (a, b) -> a
snd :: (a, b) -> b
id :: a -> a
const :: a -> b -> a
map :: (a -> b) -> [a] -> [b]
filter :: (a -> Bool) -> [a] -> [a]
foldr :: (a -> b -> b) -> b -> [a] -> b
foldl, foldl' :: (b -> a -> b) -> b -> [a] -> b
length :: [a] -> Int
head :: [a] -> a
tail :: [a] -> [a]
null :: [a] -> Bool
reverse :: [a] -> [a]
take, drop :: Int -> [a] -> [a]
zip :: [a] -> [b] -> [(a, b)]
zipWith :: (a -> b -> c) -> [a] -> [b] -> [c]
repeat :: a -> [a]
iterate :: (a -> a) -> a -> [a]
round :: Double -> Int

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
  toInteger :: a -> Integer

class Enum a where
  succ, pred :: a -> a
  toEnum :: Int -> a
  fromEnum :: a -> Int

class Functor f where
  fmap :: (a -> b) -> f a -> f b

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
  abs = prim'absInt
  signum = prim'signumInt
  fromInteger = id

instance Integral Int where
  quot = prim'quotInt
  rem = prim'remInt
  div = prim'divInt
  mod = prim'modInt
  toInteger = id

instance Enum Int where
  succ x = x + 1
  pred x = x - 1
  toEnum = id
  fromEnum = id

instance Show Int where
  showsPrec d n = showParen (d > 6 && n < 0) (showString (prim'showInt n))
  show = prim'showInt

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
  fromInteger = prim'intToDouble

instance Fractional Double where
  (/) = prim'divDouble
  fromRational = id

instance Show Double where
  showsPrec d x = showParen (d > 6 && x < 0.0) (showString (prim'showDouble x))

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
  succ c = prim'chr (prim'ord c + 1)
  pred c = prim'chr (prim'ord c - 1)
  toEnum = prim'chr
  fromEnum = prim'ord

instance Show Char where
  showsPrec _ c s = '\'' : showLitChar c ('\'' : s)
  showList cs s = '"' : showLitString cs ('"' : s)

instance Eq Bool where
  True == True = True
  False == False = True
  _ == _ = False

instance Ord Bool where
  compare x y = compare (boolIndex x) (boolIndex y)

instance Show Bool where
  showsPrec _ True = showString "True"
  showsPrec _ False = showString "False"

instance Eq Ordering where
  x == y = orderingIndex x == orderingIndex y

instance Ord Ordering where
  compare x y = compare (orderingIndex x) (orderingIndex y)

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

instance Show () where
  showsPrec _ _ = showString "()"

-- Lists, Maybe, Either, tuples ---------------------------------------------------------

instance Eq a => Eq [a] where
  [] == [] = True
  (x:xs) == (y:ys) = x == y && xs == ys
  _ == _ = False

instance Ord a => Ord [a] where
  compare [] [] = EQ
  compare [] (_:_) = LT
  compare (_:_) [] = GT
  compare (x:xs) (y:ys) = case compare x y of { EQ -> compare xs ys; r -> r }

instance Show a => Show [a] where
  showsPrec _ xs = showList xs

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

instance (Eq a, Eq b) => Eq (a, b) where
  (a, b) == (c, d) = a == c && b == d

instance (Ord a, Ord b) => Ord (a, b) where
  compare (a, b) (c, d) = case compare a c of { EQ -> compare b d; r -> r }

instance (Show a, Show b) => Show (a, b) where
  showsPrec _ (a, b) s = '(' : shows a (',' : shows b (')' : s))

instance (Eq a, Eq b, Eq c) => Eq (a, b, c) where
  (a, b, c) == (d, e, f) = a == d && b == e && c == f

instance (Ord a, Ord b, Ord c) => Ord (a, b, c) where
  compare (a, b, c) (d, e, f) = case compare a d of { EQ -> case compare b e of { EQ -> compare c f; r -> r }; r -> r }

instance (Show a, Show b, Show c) => Show (a, b, c) where
  showsPrec _ (a, b, c) s = '(' : shows a (',' : shows b (',' : shows c (')' : s)))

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
seq = prim'seq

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

mapM :: Monad m => (a -> m b) -> [a] -> m [b]
mapM _ [] = return []
mapM f (x:xs) = f x >>= \y -> mapM f xs >>= \ys -> return (y : ys)

mapM_ :: Monad m => (a -> m b) -> [a] -> m ()
mapM_ _ [] = return ()
mapM_ f (x:xs) = f x >> mapM_ f xs

sequence :: Monad m => [m a] -> m [a]
sequence ms = mapM id ms

sequence_ :: Monad m => [m a] -> m ()
sequence_ ms = mapM_ id ms

fromIntegral :: (Integral a, Num b) => a -> b
fromIntegral x = fromInteger (toInteger x)

even, odd :: Integral a => a -> Bool
even n = n `rem` 2 == 0
odd n = not (even n)

sum :: Num a => [a] -> a
sum xs = foldl' (+) 0 xs

product :: Num a => [a] -> a
product xs = foldl' (*) 1 xs

maximum :: Ord a => [a] -> a
maximum (x:xs) = foldl' max x xs
maximum [] = error "Prelude.maximum: empty list"

minimum :: Ord a => [a] -> a
minimum (x:xs) = foldl' min x xs
minimum [] = error "Prelude.minimum: empty list"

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
concat xss = foldr (++) [] xss

concatMap :: (a -> [b]) -> [a] -> [b]
concatMap f xs = foldr (\x acc -> f x ++ acc) [] xs

elem, notElem :: Eq a => a -> [a] -> Bool
elem _ [] = False
elem x (y:ys) = x == y || elem x ys
notElem x ys = not (elem x ys)

lookup :: Eq a => a -> [(a, b)] -> Maybe b
lookup _ [] = Nothing
lookup k ((k', v):rest) = if k == k' then Just v else lookup k rest

replicate :: Int -> a -> [a]
replicate n x = if n <= 0 then [] else x : replicate (n - 1) x

and, or :: [Bool] -> Bool
and xs = foldr (&&) True xs
or xs = foldr (||) False xs

any, all :: (a -> Bool) -> [a] -> Bool
any p xs = or (map p xs)
all p xs = and (map p xs)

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
x ^ n = if n == 0 then 1 else x * (x ^ (n - 1))

gcd :: Integral a => a -> a -> a
gcd a b = if b == 0 then abs a else gcd b (a `rem` b)

subtract :: Num a => a -> a -> a
subtract x y = y - x
