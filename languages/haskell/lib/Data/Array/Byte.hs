{-# LANGUAGE MagicHash #-}
{-# LANGUAGE TypeFamilies #-}
-- Byte arrays backed by GHC ByteArray# (ADR 0135, ADR 0132).
module Data.Array.Byte
  ( ByteArray (..)
  , sizeofByteArray
  , indexByteArray
  , byteArrayFromList
  ) where

import Prelude
import Data.Word (Word8)
import GHC.Exts
  ( ByteArray#
  , Int (..)
  , indexWord8Array#
  , sizeofByteArray#
  , unsafeCoerce#
  , word2Int#
  , word8ToWord#
  )
import qualified Data.ByteString as BS
import Data.ByteString.Internal (fromHostBytes, toHostBytes)
import qualified GHC.IsList as L

prim'narrowWord8 :: Int -> Word8

newtype ByteArray = ByteArray ByteArray#

sizeofByteArray :: ByteArray -> Int
sizeofByteArray (ByteArray ba#) = I# (sizeofByteArray# ba#)

indexByteArray :: ByteArray -> Int -> Word8
indexByteArray (ByteArray ba#) (I# i#) =
  let n = I# (sizeofByteArray# ba#)
   in if I# i# < 0 || I# i# >= n
        then error "Data.Array.Byte.indexByteArray: index out of bounds"
        else prim'narrowWord8 (I# (word2Int# (word8ToWord# (indexWord8Array# ba# i#))))

byteArrayFromList :: [Word8] -> ByteArray
byteArrayFromList xs = ByteArray (unsafeCoerce# (toHostBytes (BS.pack xs)))

instance Eq ByteArray where
  a == b =
    let n = sizeofByteArray a
     in n == sizeofByteArray b && go 0 n
    where
      go i n
        | i >= n = True
        | indexByteArray a i == indexByteArray b i = go (i + 1) n
        | otherwise = False

instance Show ByteArray where
  showsPrec _ ba = showString "[" . go 0
    where
      n = sizeofByteArray ba
      go i
        | i >= n = showChar ']'
        | otherwise = showString (if i == 0 then "0x" else ", 0x") . showByte (fromIntegral (indexByteArray ba i)) . go (i + 1)
      showByte :: Int -> ShowS
      showByte w = showChar (digit (w `quot` 16)) . showChar (digit (w `rem` 16))
      digit d = "0123456789abcdef" !! d

-- GHC compares the sizes first, and the bytes only when they are equal.
instance Ord ByteArray where
  compare a b = case compare n (sizeofByteArray b) of
    EQ -> go 0
    r -> r
    where
      n = sizeofByteArray a
      go i
        | i >= n = EQ
        | otherwise = case compare (indexByteArray a i) (indexByteArray b i) of
            EQ -> go (i + 1)
            r -> r

-- A ByteArray# is the bytes of the intermediate representation.
bytesOf :: ByteArray -> BS.ByteString
bytesOf (ByteArray ba#) = fromHostBytes (unsafeCoerce# ba#)

instance Semigroup ByteArray where
  a <> b = ByteArray (unsafeCoerce# (toHostBytes (bytesOf a <> bytesOf b)))

instance Monoid ByteArray where
  mempty = byteArrayFromList []

instance L.IsList ByteArray where
  type Item ByteArray = Word8
  fromList = byteArrayFromList
  fromListN n xs
    | n < 0 = failure "ByteArrayFromListN: specified size is negative"
    | otherwise = go 0 xs
    where
      -- GHC writes each element before it looks at the rest.
      go i [] = if i == n then byteArrayFromList xs else failure (known "less")
      go i (y : ys) = if i < n then y `seq` go (i + 1) ys else failure (known "greater")
      known how = "byteArrayFromListN: list length " ++ how ++ " than specified size"
      failure what = errorWithoutStackTrace ("Data.Array.Byte." ++ what)
  toList a = go 0
    where
      n = sizeofByteArray a
      go i = if i >= n then [] else indexByteArray a i : go (i + 1)
