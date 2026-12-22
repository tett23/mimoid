-- The signed integer types of a fixed width (ADR 0173). A value is the 64 bits of an Int in
-- the canonical form of its type, so that the comparisons need no conversion. The builtins
-- wrap their results to the width.
module GHC.Int
  ( Int8
  , Int16
  , Int32
  , Int64
  ) where

data Int8
data Int16
data Int32
data Int64

prim'narrowInt8 :: Int -> Int8
prim'int8ToInt :: Int8 -> Int
prim'addInt8, prim'subInt8, prim'mulInt8 :: Int8 -> Int8 -> Int8
prim'quotInt8, prim'remInt8, prim'divInt8, prim'modInt8 :: Int8 -> Int8 -> Int8
prim'negInt8 :: Int8 -> Int8
prim'eqInt8, prim'neInt8, prim'ltInt8, prim'leInt8, prim'gtInt8, prim'geInt8 :: Int8 -> Int8 -> Bool

prim'narrowInt16 :: Int -> Int16
prim'int16ToInt :: Int16 -> Int
prim'addInt16, prim'subInt16, prim'mulInt16 :: Int16 -> Int16 -> Int16
prim'quotInt16, prim'remInt16, prim'divInt16, prim'modInt16 :: Int16 -> Int16 -> Int16
prim'negInt16 :: Int16 -> Int16
prim'eqInt16, prim'neInt16, prim'ltInt16, prim'leInt16, prim'gtInt16, prim'geInt16 :: Int16 -> Int16 -> Bool

prim'narrowInt32 :: Int -> Int32
prim'int32ToInt :: Int32 -> Int
prim'addInt32, prim'subInt32, prim'mulInt32 :: Int32 -> Int32 -> Int32
prim'quotInt32, prim'remInt32, prim'divInt32, prim'modInt32 :: Int32 -> Int32 -> Int32
prim'negInt32 :: Int32 -> Int32
prim'eqInt32, prim'neInt32, prim'ltInt32, prim'leInt32, prim'gtInt32, prim'geInt32 :: Int32 -> Int32 -> Bool

prim'narrowInt64 :: Int -> Int64
prim'int64ToInt :: Int64 -> Int
prim'addInt64, prim'subInt64, prim'mulInt64 :: Int64 -> Int64 -> Int64
prim'quotInt64, prim'remInt64, prim'divInt64, prim'modInt64 :: Int64 -> Int64 -> Int64
prim'negInt64 :: Int64 -> Int64
prim'eqInt64, prim'neInt64, prim'ltInt64, prim'leInt64, prim'gtInt64, prim'geInt64 :: Int64 -> Int64 -> Bool

instance Eq Int8 where
  (==) = prim'eqInt8
  (/=) = prim'neInt8

instance Ord Int8 where
  (<) = prim'ltInt8
  (<=) = prim'leInt8
  (>) = prim'gtInt8
  (>=) = prim'geInt8
  compare x y = if prim'ltInt8 x y then LT else if prim'eqInt8 x y then EQ else GT

instance Num Int8 where
  (+) = prim'addInt8
  (-) = prim'subInt8
  (*) = prim'mulInt8
  negate = prim'negInt8
  abs x = if x < 0 then prim'negInt8 x else x
  signum x = if x < 0 then -1 else if x == 0 then 0 else 1
  fromInteger = prim'narrowInt8
  fromWordBits = prim'narrowInt8

instance Integral Int8 where
  quot = prim'quotInt8
  rem = prim'remInt8
  div = prim'divInt8
  mod = prim'modInt8
  quotRem a b = if b == 0 then prim'divZeroError else (prim'quotInt8 a b, prim'remInt8 a b)
  divMod a b = if b == 0 then prim'divZeroError else (prim'divInt8 a b, prim'modInt8 a b)
  toInteger = prim'int8ToInt
  integralToNum x = fromInteger (prim'int8ToInt x)

instance Real Int8 where
  toRational x = prim'intToDouble (prim'int8ToInt x)

instance Bounded Int8 where
  minBound = -128
  maxBound = 127

instance Enum Int8 where
  succ x = if x == maxBound then prim'succError "Int8" else x + 1
  pred x = if x == minBound then prim'predError "Int8" else x - 1
  toEnum n =
    if n < (-128) || n > 127 then prim'toEnumError "Int8" n "(-128,127)" else prim'narrowInt8 n
  fromEnum = prim'int8ToInt
  enumFrom x = enumFromTo x maxBound
  enumFromThen x y = enumFromThenTo x y (if y >= x then maxBound else minBound)
  enumFromTo x y = map prim'narrowInt8 (enumFromToInt (prim'int8ToInt x) (prim'int8ToInt y))
  enumFromThenTo x y z =
    map prim'narrowInt8 (enumFromThenToInt (prim'int8ToInt x) (prim'int8ToInt y) (prim'int8ToInt z))

instance Show Int8 where
  showsPrec d x = showsPrec d (prim'int8ToInt x)

instance Read Int8 where
  readsPrec _ s = [(prim'narrowInt8 n, rest) | (n, rest) <- prim'readInt s]

instance Eq Int16 where
  (==) = prim'eqInt16
  (/=) = prim'neInt16

instance Ord Int16 where
  (<) = prim'ltInt16
  (<=) = prim'leInt16
  (>) = prim'gtInt16
  (>=) = prim'geInt16
  compare x y = if prim'ltInt16 x y then LT else if prim'eqInt16 x y then EQ else GT

instance Num Int16 where
  (+) = prim'addInt16
  (-) = prim'subInt16
  (*) = prim'mulInt16
  negate = prim'negInt16
  abs x = if x < 0 then prim'negInt16 x else x
  signum x = if x < 0 then -1 else if x == 0 then 0 else 1
  fromInteger = prim'narrowInt16
  fromWordBits = prim'narrowInt16

instance Integral Int16 where
  quot = prim'quotInt16
  rem = prim'remInt16
  div = prim'divInt16
  mod = prim'modInt16
  quotRem a b = if b == 0 then prim'divZeroError else (prim'quotInt16 a b, prim'remInt16 a b)
  divMod a b = if b == 0 then prim'divZeroError else (prim'divInt16 a b, prim'modInt16 a b)
  toInteger = prim'int16ToInt
  integralToNum x = fromInteger (prim'int16ToInt x)

instance Real Int16 where
  toRational x = prim'intToDouble (prim'int16ToInt x)

instance Bounded Int16 where
  minBound = -32768
  maxBound = 32767

instance Enum Int16 where
  succ x = if x == maxBound then prim'succError "Int16" else x + 1
  pred x = if x == minBound then prim'predError "Int16" else x - 1
  toEnum n =
    if n < (-32768) || n > 32767 then prim'toEnumError "Int16" n "(-32768,32767)" else prim'narrowInt16 n
  fromEnum = prim'int16ToInt
  enumFrom x = enumFromTo x maxBound
  enumFromThen x y = enumFromThenTo x y (if y >= x then maxBound else minBound)
  enumFromTo x y = map prim'narrowInt16 (enumFromToInt (prim'int16ToInt x) (prim'int16ToInt y))
  enumFromThenTo x y z =
    map prim'narrowInt16 (enumFromThenToInt (prim'int16ToInt x) (prim'int16ToInt y) (prim'int16ToInt z))

instance Show Int16 where
  showsPrec d x = showsPrec d (prim'int16ToInt x)

instance Read Int16 where
  readsPrec _ s = [(prim'narrowInt16 n, rest) | (n, rest) <- prim'readInt s]

instance Eq Int32 where
  (==) = prim'eqInt32
  (/=) = prim'neInt32

instance Ord Int32 where
  (<) = prim'ltInt32
  (<=) = prim'leInt32
  (>) = prim'gtInt32
  (>=) = prim'geInt32
  compare x y = if prim'ltInt32 x y then LT else if prim'eqInt32 x y then EQ else GT

instance Num Int32 where
  (+) = prim'addInt32
  (-) = prim'subInt32
  (*) = prim'mulInt32
  negate = prim'negInt32
  abs x = if x < 0 then prim'negInt32 x else x
  signum x = if x < 0 then -1 else if x == 0 then 0 else 1
  fromInteger = prim'narrowInt32
  fromWordBits = prim'narrowInt32

instance Integral Int32 where
  quot = prim'quotInt32
  rem = prim'remInt32
  div = prim'divInt32
  mod = prim'modInt32
  quotRem a b = if b == 0 then prim'divZeroError else (prim'quotInt32 a b, prim'remInt32 a b)
  divMod a b = if b == 0 then prim'divZeroError else (prim'divInt32 a b, prim'modInt32 a b)
  toInteger = prim'int32ToInt
  integralToNum x = fromInteger (prim'int32ToInt x)

instance Real Int32 where
  toRational x = prim'intToDouble (prim'int32ToInt x)

instance Bounded Int32 where
  minBound = -2147483648
  maxBound = 2147483647

instance Enum Int32 where
  succ x = if x == maxBound then prim'succError "Int32" else x + 1
  pred x = if x == minBound then prim'predError "Int32" else x - 1
  toEnum n =
    if n < (-2147483648) || n > 2147483647 then prim'toEnumError "Int32" n "(-2147483648,2147483647)" else prim'narrowInt32 n
  fromEnum = prim'int32ToInt
  enumFrom x = enumFromTo x maxBound
  enumFromThen x y = enumFromThenTo x y (if y >= x then maxBound else minBound)
  enumFromTo x y = map prim'narrowInt32 (enumFromToInt (prim'int32ToInt x) (prim'int32ToInt y))
  enumFromThenTo x y z =
    map prim'narrowInt32 (enumFromThenToInt (prim'int32ToInt x) (prim'int32ToInt y) (prim'int32ToInt z))

instance Show Int32 where
  showsPrec d x = showsPrec d (prim'int32ToInt x)

instance Read Int32 where
  readsPrec _ s = [(prim'narrowInt32 n, rest) | (n, rest) <- prim'readInt s]

instance Eq Int64 where
  (==) = prim'eqInt64
  (/=) = prim'neInt64

instance Ord Int64 where
  (<) = prim'ltInt64
  (<=) = prim'leInt64
  (>) = prim'gtInt64
  (>=) = prim'geInt64
  compare x y = if prim'ltInt64 x y then LT else if prim'eqInt64 x y then EQ else GT

instance Num Int64 where
  (+) = prim'addInt64
  (-) = prim'subInt64
  (*) = prim'mulInt64
  negate = prim'negInt64
  abs x = if x < 0 then prim'negInt64 x else x
  signum x = if x < 0 then -1 else if x == 0 then 0 else 1
  fromInteger = prim'narrowInt64
  fromWordBits = prim'narrowInt64

instance Integral Int64 where
  quot = prim'quotInt64
  rem = prim'remInt64
  div = prim'divInt64
  mod = prim'modInt64
  quotRem a b = if b == 0 then prim'divZeroError else (prim'quotInt64 a b, prim'remInt64 a b)
  divMod a b = if b == 0 then prim'divZeroError else (prim'divInt64 a b, prim'modInt64 a b)
  toInteger = prim'int64ToInt
  integralToNum x = fromInteger (prim'int64ToInt x)

instance Real Int64 where
  toRational x = prim'intToDouble (prim'int64ToInt x)

instance Bounded Int64 where
  minBound = -9223372036854775808
  maxBound = 9223372036854775807

instance Enum Int64 where
  succ x = if x == maxBound then prim'succError "Int64" else x + 1
  pred x = if x == minBound then prim'predError "Int64" else x - 1
  toEnum = prim'narrowInt64
  fromEnum = prim'int64ToInt
  enumFrom x = enumFromTo x maxBound
  enumFromThen x y = enumFromThenTo x y (if y >= x then maxBound else minBound)
  enumFromTo x y = map prim'narrowInt64 (enumFromToInt (prim'int64ToInt x) (prim'int64ToInt y))
  enumFromThenTo x y z =
    map prim'narrowInt64 (enumFromThenToInt (prim'int64ToInt x) (prim'int64ToInt y) (prim'int64ToInt z))

instance Show Int64 where
  showsPrec d x = showsPrec d (prim'int64ToInt x)

instance Read Int64 where
  readsPrec _ s = [(prim'narrowInt64 n, rest) | (n, rest) <- prim'readInt s]
