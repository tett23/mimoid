{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
-- Byte strings (ADR 0049, ADR 0198). A ByteString is a part of a byte string of the
-- intermediate representation, which is not changed after it is made. The functions here
-- take and give the bytes as Ints from 0 to 255; Data.ByteString gives them the type Word8
-- (ADR 0173).
--
-- Only the base library sees the names of the second group (`library_only` in
-- `infer/exports.rs`).
module Data.ByteString.Internal
  ( ByteString (..)
  , empty
  , unsafeCreate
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
  , toHostBytes
  , fromHostBytes
  , fromForeign
  ) where

import Prelude hiding (length)
import qualified Prelude as P
import Data.Bits ((.&.))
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
import GHC.ForeignPtr (ForeignPtr (..))
import GHC.Word (Word8)

-- The byte string of the intermediate representation.
data Bytes

-- The bytes, the offset of the first byte, and the number of bytes. The part is inside the
-- bytes: `0 <= offset`, `0 <= number` and `offset + number <= prim'bytesLen bytes`.
data ByteString = BytesSlice !Bytes !Int !Int

prim'bytesNew :: Int -> IO Bytes
prim'bytesSet :: Bytes -> Int -> Int -> IO ()
prim'bytesCopy :: Bytes -> Int -> Bytes -> Int -> Int -> IO ()
prim'bytesGet :: Bytes -> Int -> Int
prim'bytesLen :: Bytes -> Int
prim'arrayNew :: Int -> a -> IO (MutableArray# RealWorld Any)
prim'runIO :: IO a -> a
prim'seq :: a -> b -> b

-- `n` bytes, written by `fill` before they are returned.
createBytes :: Int -> (Bytes -> IO ()) -> Bytes
createBytes n fill = prim'runIO (prim'bytesNew n >>= \b -> fill b >> return b)

-- A byte string of `n` new bytes, written by `fill`.
createSlice :: Int -> (Bytes -> IO ()) -> ByteString
createSlice n fill = BytesSlice (createBytes n fill) 0 n

unsafeCreate :: Int -> (Ptr Word8 -> IO ()) -> ByteString
unsafeCreate n fill =
  createSlice (max 0 n) (\d ->
    prim'arrayNew 0 () >>= \slots -> fill (Ptr (Addr# (unsafeCoerce# d) slots 0#)))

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
