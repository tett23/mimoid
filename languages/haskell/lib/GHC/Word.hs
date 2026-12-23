-- The unsigned integer types of a fixed width (ADR 0173). A value is the 64 bits of an Int in
-- the canonical form of its type, so that the comparisons need no conversion. The builtins
-- wrap their results to the width.
module GHC.Word
  ( Word8
  , Word16
  , Word32
  , Word64
  ) where

data Word8
data Word16
data Word32
data Word64

prim'narrowWord8 :: Int -> Word8
prim'word8ToInt :: Word8 -> Int
prim'addWord8, prim'subWord8, prim'mulWord8 :: Word8 -> Word8 -> Word8
prim'quotWord8, prim'remWord8, prim'divWord8, prim'modWord8 :: Word8 -> Word8 -> Word8
prim'negWord8 :: Word8 -> Word8
prim'eqWord8, prim'neWord8, prim'ltWord8, prim'leWord8, prim'gtWord8, prim'geWord8 :: Word8 -> Word8 -> Bool

prim'narrowWord16 :: Int -> Word16
prim'word16ToInt :: Word16 -> Int
prim'addWord16, prim'subWord16, prim'mulWord16 :: Word16 -> Word16 -> Word16
prim'quotWord16, prim'remWord16, prim'divWord16, prim'modWord16 :: Word16 -> Word16 -> Word16
prim'negWord16 :: Word16 -> Word16
prim'eqWord16, prim'neWord16, prim'ltWord16, prim'leWord16, prim'gtWord16, prim'geWord16 :: Word16 -> Word16 -> Bool

prim'narrowWord32 :: Int -> Word32
prim'word32ToInt :: Word32 -> Int
prim'addWord32, prim'subWord32, prim'mulWord32 :: Word32 -> Word32 -> Word32
prim'quotWord32, prim'remWord32, prim'divWord32, prim'modWord32 :: Word32 -> Word32 -> Word32
prim'negWord32 :: Word32 -> Word32
prim'eqWord32, prim'neWord32, prim'ltWord32, prim'leWord32, prim'gtWord32, prim'geWord32 :: Word32 -> Word32 -> Bool

prim'narrowWord64 :: Int -> Word64
prim'word64ToInt :: Word64 -> Int
prim'addWord64, prim'subWord64, prim'mulWord64 :: Word64 -> Word64 -> Word64
prim'quotWord64, prim'remWord64, prim'divWord64, prim'modWord64 :: Word64 -> Word64 -> Word64
prim'negWord64 :: Word64 -> Word64
prim'eqWord64, prim'neWord64, prim'ltWord64, prim'leWord64, prim'gtWord64, prim'geWord64 :: Word64 -> Word64 -> Bool

instance Eq Word8 where
  (==) = prim'eqWord8
  (/=) = prim'neWord8

instance Ord Word8 where
  (<) = prim'ltWord8
  (<=) = prim'leWord8
  (>) = prim'gtWord8
  (>=) = prim'geWord8
  compare x y = if prim'ltWord8 x y then LT else if prim'eqWord8 x y then EQ else GT

instance Num Word8 where
  (+) = prim'addWord8
  (-) = prim'subWord8
  (*) = prim'mulWord8
  negate = prim'negWord8
  abs x = x
  signum x = if x == 0 then 0 else 1
  fromInteger = prim'narrowWord8
  fromWordBits = prim'narrowWord8

instance Integral Word8 where
  quot = prim'quotWord8
  rem = prim'remWord8
  div = prim'divWord8
  mod = prim'modWord8
  quotRem a b = if b == 0 then prim'divZeroError else (prim'quotWord8 a b, prim'remWord8 a b)
  divMod a b = if b == 0 then prim'divZeroError else (prim'divWord8 a b, prim'modWord8 a b)
  toInteger = prim'word8ToInt
  integralToNum x = fromInteger (prim'word8ToInt x)

instance Real Word8 where
  toRational x = prim'intToDouble (prim'word8ToInt x)

instance Bounded Word8 where
  minBound = 0
  maxBound = 255

instance Enum Word8 where
  succ x = if x == maxBound then prim'succError "Word8" else x + 1
  pred x = if x == minBound then prim'predError "Word8" else x - 1
  toEnum n =
    if n < 0 || n > 255 then prim'toEnumError "Word8" n "(0,255)" else prim'narrowWord8 n
  fromEnum = prim'word8ToInt
  enumFrom x = enumFromTo x maxBound
  enumFromThen x y = enumFromThenTo x y (if y >= x then maxBound else minBound)
  enumFromTo x y = map prim'narrowWord8 (enumFromToInt (prim'word8ToInt x) (prim'word8ToInt y))
  enumFromThenTo x y z =
    map prim'narrowWord8 (enumFromThenToInt (prim'word8ToInt x) (prim'word8ToInt y) (prim'word8ToInt z))

instance Show Word8 where
  showsPrec _ x = showString (prim'showInt (prim'word8ToInt x))

instance Read Word8 where
  readsPrec _ s = [(prim'narrowWord8 n, rest) | (n, rest) <- prim'readInt s]

instance Eq Word16 where
  (==) = prim'eqWord16
  (/=) = prim'neWord16

instance Ord Word16 where
  (<) = prim'ltWord16
  (<=) = prim'leWord16
  (>) = prim'gtWord16
  (>=) = prim'geWord16
  compare x y = if prim'ltWord16 x y then LT else if prim'eqWord16 x y then EQ else GT

instance Num Word16 where
  (+) = prim'addWord16
  (-) = prim'subWord16
  (*) = prim'mulWord16
  negate = prim'negWord16
  abs x = x
  signum x = if x == 0 then 0 else 1
  fromInteger = prim'narrowWord16
  fromWordBits = prim'narrowWord16

instance Integral Word16 where
  quot = prim'quotWord16
  rem = prim'remWord16
  div = prim'divWord16
  mod = prim'modWord16
  quotRem a b = if b == 0 then prim'divZeroError else (prim'quotWord16 a b, prim'remWord16 a b)
  divMod a b = if b == 0 then prim'divZeroError else (prim'divWord16 a b, prim'modWord16 a b)
  toInteger = prim'word16ToInt
  integralToNum x = fromInteger (prim'word16ToInt x)

instance Real Word16 where
  toRational x = prim'intToDouble (prim'word16ToInt x)

instance Bounded Word16 where
  minBound = 0
  maxBound = 65535

instance Enum Word16 where
  succ x = if x == maxBound then prim'succError "Word16" else x + 1
  pred x = if x == minBound then prim'predError "Word16" else x - 1
  toEnum n =
    if n < 0 || n > 65535 then prim'toEnumError "Word16" n "(0,65535)" else prim'narrowWord16 n
  fromEnum = prim'word16ToInt
  enumFrom x = enumFromTo x maxBound
  enumFromThen x y = enumFromThenTo x y (if y >= x then maxBound else minBound)
  enumFromTo x y = map prim'narrowWord16 (enumFromToInt (prim'word16ToInt x) (prim'word16ToInt y))
  enumFromThenTo x y z =
    map prim'narrowWord16 (enumFromThenToInt (prim'word16ToInt x) (prim'word16ToInt y) (prim'word16ToInt z))

instance Show Word16 where
  showsPrec _ x = showString (prim'showInt (prim'word16ToInt x))

instance Read Word16 where
  readsPrec _ s = [(prim'narrowWord16 n, rest) | (n, rest) <- prim'readInt s]

instance Eq Word32 where
  (==) = prim'eqWord32
  (/=) = prim'neWord32

instance Ord Word32 where
  (<) = prim'ltWord32
  (<=) = prim'leWord32
  (>) = prim'gtWord32
  (>=) = prim'geWord32
  compare x y = if prim'ltWord32 x y then LT else if prim'eqWord32 x y then EQ else GT

instance Num Word32 where
  (+) = prim'addWord32
  (-) = prim'subWord32
  (*) = prim'mulWord32
  negate = prim'negWord32
  abs x = x
  signum x = if x == 0 then 0 else 1
  fromInteger = prim'narrowWord32
  fromWordBits = prim'narrowWord32

instance Integral Word32 where
  quot = prim'quotWord32
  rem = prim'remWord32
  div = prim'divWord32
  mod = prim'modWord32
  quotRem a b = if b == 0 then prim'divZeroError else (prim'quotWord32 a b, prim'remWord32 a b)
  divMod a b = if b == 0 then prim'divZeroError else (prim'divWord32 a b, prim'modWord32 a b)
  toInteger = prim'word32ToInt
  integralToNum x = fromInteger (prim'word32ToInt x)

instance Real Word32 where
  toRational x = prim'intToDouble (prim'word32ToInt x)

instance Bounded Word32 where
  minBound = 0
  maxBound = 4294967295

instance Enum Word32 where
  succ x = if x == maxBound then prim'succError "Word32" else x + 1
  pred x = if x == minBound then prim'predError "Word32" else x - 1
  toEnum n =
    if n < 0 || n > 4294967295 then prim'toEnumError "Word32" n "(0,4294967295)" else prim'narrowWord32 n
  fromEnum = prim'word32ToInt
  enumFrom x = enumFromTo x maxBound
  enumFromThen x y = enumFromThenTo x y (if y >= x then maxBound else minBound)
  enumFromTo x y = map prim'narrowWord32 (enumFromToInt (prim'word32ToInt x) (prim'word32ToInt y))
  enumFromThenTo x y z =
    map prim'narrowWord32 (enumFromThenToInt (prim'word32ToInt x) (prim'word32ToInt y) (prim'word32ToInt z))

instance Show Word32 where
  showsPrec _ x = showString (prim'showInt (prim'word32ToInt x))

instance Read Word32 where
  readsPrec _ s = [(prim'narrowWord32 n, rest) | (n, rest) <- prim'readInt s]

instance Eq Word64 where
  (==) = prim'eqWord64
  (/=) = prim'neWord64

instance Ord Word64 where
  (<) = prim'ltWord64
  (<=) = prim'leWord64
  (>) = prim'gtWord64
  (>=) = prim'geWord64
  compare x y = if prim'ltWord64 x y then LT else if prim'eqWord64 x y then EQ else GT

instance Num Word64 where
  (+) = prim'addWord64
  (-) = prim'subWord64
  (*) = prim'mulWord64
  negate = prim'negWord64
  abs x = x
  signum x = if x == 0 then 0 else 1
  fromInteger = prim'narrowWord64
  fromWordBits = prim'narrowWord64

instance Integral Word64 where
  quot = prim'quotWord64
  rem = prim'remWord64
  div = prim'divWord64
  mod = prim'modWord64
  quotRem a b = if b == 0 then prim'divZeroError else (prim'quotWord64 a b, prim'remWord64 a b)
  divMod a b = if b == 0 then prim'divZeroError else (prim'divWord64 a b, prim'modWord64 a b)
  toInteger = prim'word64ToInt
  integralToNum x = fromWordBits (prim'word64ToInt x)

instance Real Word64 where
  toRational x = prim'wordBitsToDouble (prim'word64ToInt x)

instance Bounded Word64 where
  minBound = 0
  maxBound = 18446744073709551615

instance Enum Word64 where
  succ x = if x == maxBound then prim'succError "Word64" else x + 1
  pred x = if x == minBound then prim'predError "Word64" else x - 1
  toEnum n = if n < 0 then prim'toEnumError "Word64" n "(0,18446744073709551615)" else prim'narrowWord64 n
  fromEnum x =
    let n = prim'word64ToInt x
    in if n < 0 then prim'fromEnumError "Word64" (prim'showWordBits n) else n
  enumFrom x = enumFromTo x maxBound
  enumFromThen x y = enumFromThenTo x y (if y >= x then maxBound else minBound)
  enumFromTo x y = map unflip (enumFromToInt (flipTop x) (flipTop y))
    where
      flipTop w = prim'flipTopBit (prim'word64ToInt w)
      unflip n = prim'narrowWord64 (prim'flipTopBit n)
  enumFromThenTo x y z = map unflip (enumFromThenToInt (flipTop x) (flipTop y) (flipTop z))
    where
      flipTop w = prim'flipTopBit (prim'word64ToInt w)
      unflip n = prim'narrowWord64 (prim'flipTopBit n)

instance Show Word64 where
  showsPrec _ x = showString (prim'showWordBits (prim'word64ToInt x))

instance Read Word64 where
  readsPrec _ s = [(prim'narrowWord64 n, rest) | (n, rest) <- prim'readInt s]
