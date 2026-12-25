{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
{-# LANGUAGE TypeFamilies #-}
{-# LANGUAGE NoMonoLocalBinds #-}
{-# LANGUAGE CPP #-}
-- Byte strings (ADR 0049, ADR 0198). A ByteString is a part of a byte string of the
-- intermediate representation, which is not changed after it is made. The functions here
-- take and give the bytes as Ints from 0 to 255; Data.ByteString gives them the type Word8
-- (ADR 0173).
--
-- Only the base library sees the names of the second group (`library_only` in
-- `infer/exports.rs`).
module Data.ByteString.Internal
  ( ByteString (..)
  , StrictByteString
  , findIndexOrLength
  , packBytes
  , packUptoLenBytes
  , packChars
  , packUptoLenChars
  , unpackBytes
  , unpackChars
  , unpackAppendBytesLazy
  , unpackAppendCharsLazy
  , unpackAppendBytesStrict
  , unpackAppendCharsStrict
  , unsafePackLenBytes
  , unsafePackLenChars
  , empty
  , create
  , createUptoN
  , createUptoN'
  , createAndTrim
  , createAndTrim'
  , unsafeCreate
  , unsafeCreateUptoN
  , unsafeCreateUptoN'
  , mallocByteString
  , fromForeignPtr
  , fromForeignPtr0
  , toForeignPtr
  , toForeignPtr0
  , plusForeignPtr
  , unsafeWithForeignPtr
  , SizeOverflowException
  , overflowError
  , checkedAdd
  , checkedMultiply
  , w2c
  , c2w
  , isSpaceWord8
  , isSpaceChar8
  , accursedUnutterablePerformIO
  , unsafeIndex
  , length
  , fromBytes
  , toBytes

  , Bytes
  , createBytes
  , createSlice
  , pokeBytes
  , copyRaw
  , copySlice
  , slice
  , sameBytes
  , compareSlices
  , getByte
  , setByte
  , fillSlice
  , createTrimmed
  , readBounded
  , readDigits
  , toHostBytes
  , fromHostBytes
  , fromForeign
  ) where

import Prelude hiding (length)
import qualified Prelude as P
import GHC.Internal.Exception (Exception, throw)
import Data.Bits ((.&.))
import Data.String (IsString (..))
import GHC.Exts
  ( Addr# (..)
  , Any
  , Int (..)
  , MutableArray#
  , Ptr (..)
  , RealWorld
  , copyAddrToAddrNonOverlapping#
  , unsafeCoerce#
  )
#ifdef MIMOID_FFI
import GHC.ForeignPtr (ForeignPtr (..), ForeignPtrContents (..), touchAddr#)
#else
import GHC.ForeignPtr (ForeignPtr (..), ForeignPtrContents (..))
#endif
import GHC.IsList (IsList (..))
import GHC.Word (Word8)

-- The byte string of the intermediate representation.
data Bytes

-- The bytes, the offset of the first byte, and the number of bytes. The part is inside the
-- bytes: `0 <= offset`, `0 <= number` and `offset + number <= prim'bytesLen bytes`.
data ByteString = BytesSlice !Bytes !Int !Int

type StrictByteString = ByteString

prim'bytesNew :: Int -> IO Bytes
prim'bytesSet :: Bytes -> Int -> Int -> IO ()
prim'bytesCopy :: Bytes -> Int -> Bytes -> Int -> Int -> IO ()
prim'bytesGet :: Bytes -> Int -> Int
prim'bytesLen :: Bytes -> Int
prim'narrowWord8 :: Int -> Word8
prim'word8ToInt :: Word8 -> Int
prim'arrayNew :: Int -> a -> IO (MutableArray# RealWorld Any)
prim'runIO :: IO a -> a
prim'seq :: a -> b -> b

-- `n` bytes, written by `fill` before they are returned.
createBytes :: Int -> (Bytes -> IO ()) -> Bytes
createBytes n fill = prim'runIO (prim'bytesNew n >>= \b -> fill b >> return b)

-- A byte string of `n` new bytes, written by `fill`.
createSlice :: Int -> (Bytes -> IO ()) -> ByteString
createSlice n fill = BytesSlice (createBytes n fill) 0 n

-- The address of the first of the bytes.
pointerTo :: Bytes -> IO (Ptr a)
pointerTo d = prim'arrayNew 0 () >>= \slots -> return (Ptr (Addr# (unsafeCoerce# d) slots 0#))

create :: Int -> (Ptr Word8 -> IO ()) -> IO ByteString
create n fill = createUptoN' n (\p -> fill p >> return (n, ())) >>= \r -> return (fst r)

createUptoN :: Int -> (Ptr Word8 -> IO Int) -> IO ByteString
createUptoN n fill = createUptoN' n (\p -> fill p >>= \k -> return (k, ())) >>= \r -> return (fst r)

createUptoN' :: Int -> (Ptr Word8 -> IO (Int, a)) -> IO (ByteString, a)
createUptoN' n fill =
  prim'bytesNew (max 0 n) >>= \d ->
    pointerTo d >>= fill >>= \r -> case r of
      (k, x) -> k `prim'seq` return (slice 0 k (BytesSlice d 0 k), x)

createAndTrim :: Int -> (Ptr Word8 -> IO Int) -> IO ByteString
createAndTrim n fill =
  createAndTrim' n (\p -> fill p >>= \k -> return (0, k, ())) >>= \r -> return (fst r)

-- A result shorter than what was made does not keep the rest.
createAndTrim' :: Int -> (Ptr Word8 -> IO (Int, Int, a)) -> IO (ByteString, a)
createAndTrim' n fill =
  prim'bytesNew (max 0 n) >>= \d ->
    pointerTo d >>= fill >>= \r -> case r of
      (from, k, x) ->
        let b = trimmed d n from k
        in b `prim'seq` return (b, x)

trimmed :: Bytes -> Int -> Int -> Int -> ByteString
trimmed d n from k
  | k >= n = BytesSlice d 0 n
  | k <= 0 = empty
  | otherwise = createSlice k (\t -> prim'bytesCopy t 0 d from k)

-- `n` new bytes, of which `fill` says how many it wrote.
createTrimmed :: Int -> (Bytes -> IO (Int, a)) -> (ByteString, a)
createTrimmed n fill =
  prim'runIO (prim'bytesNew n >>= \d -> fill d >>= \r -> case r of
    (k, x) -> let b = trimmed d n 0 k in b `prim'seq` return (b, x))

unsafeCreate :: Int -> (Ptr Word8 -> IO ()) -> ByteString
unsafeCreate n fill = createSlice (max 0 n) (\d -> pointerTo d >>= fill)

unsafeCreateUptoN :: Int -> (Ptr Word8 -> IO Int) -> ByteString
unsafeCreateUptoN n fill = prim'runIO (createUptoN n fill)

unsafeCreateUptoN' :: Int -> (Ptr Word8 -> IO (Int, a)) -> (ByteString, a)
unsafeCreateUptoN' n fill = prim'runIO (createUptoN' n fill)

mallocByteString :: Int -> IO (ForeignPtr a)
mallocByteString n =
  prim'bytesNew (max 0 n) >>= pointerTo >>= \p -> case p of
    Ptr a -> return (ForeignPtr a PlainForeignPtr)

-- The bytes at each index of a new byte string, from the first to the last.
fillSlice :: Int -> (Int -> Word8) -> ByteString
fillSlice n byte = createSlice n (go 0)
  where
    go i d
      | i >= n = return ()
      | otherwise = setByte d i (byte i) >> go (i + 1) d

getByte :: Bytes -> Int -> Word8
getByte b i = prim'narrowWord8 (prim'bytesGet b i)

setByte :: Bytes -> Int -> Word8 -> IO ()
setByte b i w = let v = prim'word8ToInt w in prim'seq v (prim'bytesSet b i v)

accursedUnutterablePerformIO :: IO a -> a
accursedUnutterablePerformIO = prim'runIO

unsafeIndex :: ByteString -> Int -> Int
unsafeIndex (BytesSlice b o _) i = prim'bytesGet b (o + i)

-- Write a byte (the low 8 bits of the Int) into bytes being created.
pokeBytes :: Bytes -> Int -> Int -> IO ()
pokeBytes b i x = let v = x .&. 255 in prim'seq v (prim'bytesSet b i v)

length :: ByteString -> Int
length (BytesSlice _ _ n) = n

-- Copy `n` bytes of `src` from `from` into `dst` at `to`.
copyRaw :: Bytes -> Int -> Bytes -> Int -> Int -> IO ()
copyRaw dst to src from n = prim'bytesCopy dst to src from n

-- Copy all the bytes of a byte string into `dst` at `to`.
copySlice :: Bytes -> Int -> ByteString -> IO ()
copySlice dst to (BytesSlice src o n) = prim'bytesCopy dst to src o n

-- `n` bytes from byte `from` of the byte string, which must have them. An empty part does
-- not keep the bytes.
slice :: Int -> Int -> ByteString -> ByteString
slice from n (BytesSlice b o _) = if n <= 0 then empty else BytesSlice b (o + from) n

fromBytes :: [Int] -> ByteString
fromBytes xs = createSlice (P.length xs) (\b -> prim'seq (pokeAll b 0 xs) (return ()))
  where
    pokeAll _ _ [] = ()
    pokeAll b i (y:ys) =
      let i' = i + 1
      in prim'seq i' (prim'seq (prim'runIO (pokeBytes b i y)) (pokeAll b i' ys))

toBytes :: ByteString -> [Int]
toBytes (BytesSlice b o n) = go o
  where
    end = o + n
    go i = if i >= end then [] else prim'bytesGet b i : go (i + 1)

empty :: ByteString
empty = fromBytes []

-- What a host gets for a byte string and gives for one (ADR 0050).
toHostBytes :: ByteString -> Bytes
toHostBytes (BytesSlice b o n) =
  if o == 0 && n == prim'bytesLen b
    then b
    else createBytes n (\d -> prim'bytesCopy d 0 b o n)

fromHostBytes :: Bytes -> ByteString
fromHostBytes b = BytesSlice b 0 (prim'bytesLen b)

-- The constructor `BS` as an expression. The offset of an address of C memory is the
-- address, and its byte array is empty (ADR 0184), so its bytes are copied.
fromForeign :: ForeignPtr Word8 -> Int -> ByteString
fromForeign (ForeignPtr (Addr# buf slots off) _) n
  | n <= 0 = empty
  | prim'bytesLen (unsafeCoerce# buf) == 0 = copyIn (Addr# buf slots off) n
  | otherwise = BytesSlice (unsafeCoerce# buf) (I# off) n
  where
    copyIn src (I# len) =
      createSlice (I# len) (\d ->
        IO (\s0 -> (# copyAddrToAddrNonOverlapping# src (Addr# (unsafeCoerce# d) slots 0#) len s0, () #)))

-- Whether `n` bytes of `a` from `i` are those of `b` from `j`.
sameBytes :: Bytes -> Int -> Bytes -> Int -> Int -> Bool
sameBytes a i b j n =
  n <= 0 || (prim'bytesGet a i == prim'bytesGet b j && sameBytes a (i + 1) b (j + 1) (n - 1))

instance Eq ByteString where
  BytesSlice a ao an == BytesSlice b bo bn = an == bn && sameBytes a ao b bo an

-- The first difference decides, and then the length.
compareSlices :: ByteString -> ByteString -> Ordering
compareSlices (BytesSlice a ao an) (BytesSlice b bo bn) = go 0
  where
    n = min an bn
    go i
      | i >= n = compare an bn
      | otherwise =
          let x = prim'bytesGet a (ao + i)
              y = prim'bytesGet b (bo + i)
          in if x == y then go (i + 1) else compare x y

instance Ord ByteString where
  compare = compareSlices

instance Show ByteString where
  showsPrec d b = showsPrec d (unpackChars b)

instance Read ByteString where
  readsPrec d s = [(packChars x, y) | (x, y) <- readsPrec d s]

instance Semigroup ByteString where
  a@(BytesSlice _ _ la) <> b@(BytesSlice _ _ lb)
    | la == 0 = b
    | lb == 0 = a
    | otherwise =
        createSlice (checkedAdd "append" la lb) (\d -> copySlice d 0 a >> copySlice d la b)
  stimes n b
    | n < 0 = error "stimes @ByteString: non-negative multiplier expected"
    | n == 0 || length b == 0 = empty
    | n == 1 = b
    | toInteger n > toInteger (maxBound :: Int) = overflowError "stimes"
    | otherwise =
        let len = length b
            total = checkedMultiply "stimes" (fromIntegral n) len
            go d at = if at >= total then return () else copySlice d at b >> go d (at + len)
        in createSlice total (\d -> go d 0)

instance Monoid ByteString where
  mempty = empty
  mconcat = concatSlices

-- One of the byte strings if the others are empty.
concatSlices :: [ByteString] -> ByteString
concatSlices bs = case filter (\b -> length b /= 0) bs of
  [] -> empty
  [b] -> b
  parts ->
    let total = foldl' (\n b -> checkedAdd "concat" n (length b)) 0 parts
        go _ _ [] = return ()
        go d at (x : xs) = copySlice d at x >> go d (at + length x) xs
    in createSlice total (\d -> go d 0 parts)

instance IsString ByteString where
  fromString = packChars

instance IsList ByteString where
  type Item ByteString = Word8
  fromList = packBytes
  toList = unpackBytes

-- A list of Word8 is the same data as the list of its bytes as Ints.
packBytes :: [Word8] -> ByteString
packBytes ws = fromBytes (unsafeCoerce# ws)

unpackBytes :: ByteString -> [Word8]
unpackBytes b = unsafeCoerce# (toBytes b)

packChars :: String -> ByteString
packChars s = fromBytes (P.map prim'ord s)

unpackChars :: ByteString -> String
unpackChars b = P.map prim'chr (toBytes b)

unpackAppendBytesLazy :: ByteString -> [Word8] -> [Word8]
unpackAppendBytesLazy (BytesSlice b o n) rest = go o
  where
    end = o + n
    go i = if i >= end then rest else getByte b i : go (i + 1)

unpackAppendCharsLazy :: ByteString -> String -> String
unpackAppendCharsLazy (BytesSlice b o n) rest = go o
  where
    end = o + n
    go i = if i >= end then rest else prim'chr (prim'bytesGet b i) : go (i + 1)

-- As many of the values as the length allows, and the others.
unpackAppendBytesStrict :: ByteString -> [Word8] -> [Word8]
unpackAppendBytesStrict b rest = foldr (:) rest (unpackBytes b)

unpackAppendCharsStrict :: ByteString -> String -> String
unpackAppendCharsStrict b rest = foldr (:) rest (unpackChars b)

-- The number must be the length of the list.
unsafePackLenBytes :: Int -> [Word8] -> ByteString
unsafePackLenBytes n ws = fst (packUptoLenBytes n ws)

unsafePackLenChars :: Int -> String -> ByteString
unsafePackLenChars n cs = fst (packUptoLenChars n cs)

packUptoLenBytes :: Int -> [Word8] -> (ByteString, [Word8])
packUptoLenBytes n ws = createTrimmed n (go 0 ws)
  where
    go i (x : xs) d | i < n = setByte d i x >> go (i + 1) xs d
    go i xs _ = return (i, xs)

packUptoLenChars :: Int -> String -> (ByteString, String)
packUptoLenChars n cs = createTrimmed n (go 0 cs)
  where
    go i (x : xs) d | i < n = pokeBytes d i (prim'ord x) >> go (i + 1) xs d
    go i xs _ = return (i, xs)

-- The index of the first byte that satisfies the predicate, or the length.
findIndexOrLength :: (Word8 -> Bool) -> ByteString -> Int
findIndexOrLength p (BytesSlice b o n) = go 0
  where
    go i = if i >= n || p (getByte b (o + i)) then i else go (i + 1)

w2c :: Word8 -> Char
w2c w = prim'chr (prim'word8ToInt w)

c2w :: Char -> Word8
c2w c = prim'narrowWord8 (prim'ord c)

isSpaceWord8 :: Word8 -> Bool
isSpaceWord8 w = isSpaceByte (prim'word8ToInt w)

isSpaceChar8 :: Char -> Bool
isSpaceChar8 c = isSpaceByte (prim'ord c)

isSpaceByte :: Int -> Bool
isSpaceByte n = n == 32 || n == 160 || (n >= 9 && n <= 13)

fromForeignPtr :: ForeignPtr Word8 -> Int -> Int -> ByteString
fromForeignPtr p o n = fromForeign (plusForeignPtr p o) n

fromForeignPtr0 :: ForeignPtr Word8 -> Int -> ByteString
fromForeignPtr0 = fromForeign

toForeignPtr :: ByteString -> (ForeignPtr Word8, Int, Int)
toForeignPtr (BS p n) = (p, 0, n)

toForeignPtr0 :: ByteString -> (ForeignPtr Word8, Int)
toForeignPtr0 (BS p n) = (p, n)

plusForeignPtr :: ForeignPtr a -> Int -> ForeignPtr b
plusForeignPtr (ForeignPtr (Addr# buf slots off) c) n = case I# off + n of
  I# off' -> ForeignPtr (Addr# buf slots off') c

unsafeWithForeignPtr :: ForeignPtr a -> (Ptr a -> IO b) -> IO b
#ifdef MIMOID_FFI
unsafeWithForeignPtr (ForeignPtr a _) f = f (Ptr a) >>= \r -> touchAddr# a >> return r
#else
unsafeWithForeignPtr (ForeignPtr a _) f = f (Ptr a)
#endif

newtype SizeOverflowException = SizeOverflowException String

instance Show SizeOverflowException where
  show (SizeOverflowException s) = s

instance Exception SizeOverflowException

overflowError :: String -> a
overflowError name = throw (SizeOverflowException ("Data.ByteString." ++ name ++ ": size overflow"))

checkedAdd :: String -> Int -> Int -> Int
checkedAdd name x y = let r = x + y in if r < 0 then overflowError name else r

checkedMultiply :: String -> Int -> Int -> Int
checkedMultiply name x y =
  if y /= 0 && x > maxBound `quot` y then overflowError name else x * y

-- A decimal number at the start of `s`, which `next` takes apart. There is none if the number
-- does not fit in the type.
readBounded :: (Integral a, Bounded a) => (s -> Maybe (Word8, s)) -> s -> Maybe (a, s)
readBounded = readWithin minBound maxBound

readWithin :: Integral a => a -> a -> (s -> Maybe (Word8, s)) -> s -> Maybe (a, s)
readWithin least greatest next s0 = case next s0 of
  Just (45, s) | least < 0 -> readDigits next s >>= finish . onFirst negate
  Just (43, s) | least < 0 -> readDigits next s >>= finish
  _ -> readDigits next s0 >>= finish
  where
    onFirst f (n, s) = (f n, s)
    finish (n, s)
      | n < toInteger least || n > toInteger greatest = Nothing
      | otherwise = Just (fromInteger n, s)

-- One decimal digit or more.
readDigits :: (s -> Maybe (Word8, s)) -> s -> Maybe (Integer, s)
readDigits next s0 = case next s0 of
  Just (w, s) | isDigit w -> Just (go [] 1 (digit w) s)
  _ -> Nothing
  where
    isDigit w = w >= 48 && w <= 57
    digit w = prim'word8ToInt w - 48
    -- The digits after groups of 18, the last group first.
    go groups k n s = case next s of
      Just (w, s')
        | isDigit w ->
            if k < 18
              then let k' = k + 1; n' = n * 10 + digit w in k' `prim'seq` n' `prim'seq` go groups k' n' s'
              else let n' = digit w in n' `prim'seq` go (toInteger n : groups) 1 n' s'
      _ -> (joined groups * 10 ^ (k :: Int) + toInteger n, s)
    joined gs = case gs of
      [] -> 0
      [g] -> g
      _ -> pairs (10 ^ (18 :: Int)) gs
    pairs base gs = case merge base gs of
      [g] -> g
      more -> pairs (base * base) more
    merge base (low : high : more) = let g = high * base + low in g `prim'seq` (g : merge base more)
    merge _ gs = gs
