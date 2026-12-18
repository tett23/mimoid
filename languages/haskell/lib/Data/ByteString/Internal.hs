-- Byte strings (ADR 0049): a ByteString is the byte string of the intermediate
-- representation itself, without an offset, and is not changed after it is made.
-- The bytes are Ints from 0 to 255 (Data.Word's Word8).
module Data.ByteString.Internal
  ( ByteString
  , unsafeCreate
  , unsafeIndex
  , pokeByte
  , length
  , copyBytes
  , fromBytes
  , toBytes
  ) where

import Prelude hiding (length)
import qualified Prelude as P
import Data.Bits ((.&.))

data ByteString

prim'bytesNew :: Int -> IO ByteString
prim'bytesSet :: ByteString -> Int -> Int -> IO ()
prim'bytesGet :: ByteString -> Int -> Int
prim'bytesLen :: ByteString -> Int
prim'runIO :: IO a -> a
prim'seq :: a -> b -> b

-- A byte string of `n` bytes, written by `fill` before it is returned.
unsafeCreate :: Int -> (ByteString -> IO ()) -> ByteString
unsafeCreate n fill = prim'runIO (prim'bytesNew n >>= \b -> fill b >> return b)

unsafeIndex :: ByteString -> Int -> Int
unsafeIndex b i = prim'bytesGet b i

-- Write a byte (the low 8 bits of the Int) into a byte string being created.
pokeByte :: ByteString -> Int -> Int -> IO ()
pokeByte b i x = prim'bytesSet b i (x .&. 255)

length :: ByteString -> Int
length b = prim'bytesLen b

-- Copy `n` bytes of `src` from `from` into `dst` at `to`.
copyBytes :: ByteString -> Int -> ByteString -> Int -> Int -> IO ()
copyBytes dst to src from n =
  prim'seq (copyLoop dst to src from n) (return ())
  where
    copyLoop d ti s fi k =
      if k <= 0
        then ()
        else
          let ti' = ti + 1
              fi' = fi + 1
              k' = k - 1
          in prim'seq ti' (prim'seq fi' (prim'seq k' (prim'seq (prim'runIO (pokeByte d ti (unsafeIndex s fi))) (copyLoop d ti' s fi' k'))))

fromBytes :: [Int] -> ByteString
fromBytes xs = unsafeCreate (P.length xs) (\b -> prim'seq (pokeAll b 0 xs) (return ()))
  where
    pokeAll _ _ [] = ()
    pokeAll b i (y:ys) =
      let i' = i + 1
      in prim'seq i' (prim'seq (prim'runIO (pokeByte b i y)) (pokeAll b i' ys))

toBytes :: ByteString -> [Int]
toBytes b = go 0
  where
    n = length b
    go i = if i >= n then [] else unsafeIndex b i : go (i + 1)
