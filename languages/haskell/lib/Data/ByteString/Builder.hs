-- Builders of byte strings (ADR 0049, ADR 0101): a chunk tree of bytes.
-- The `word` functions write the low bits of their Int, big-endian.
module Data.ByteString.Builder
  ( Builder
  , byteString
  , word8
  , word16BE
  , word32BE
  , word64BE
  , toLazyByteString
  ) where

import Data.Bits ((.&.), shiftR)
import qualified Data.ByteString.Internal as S
import qualified Data.ByteString.Lazy as L
import Data.Word (Word8, Word16, Word32, Word64)

prim'seq :: a -> b -> b
prim'runIO :: IO a -> a

data Builder
  = BEmpty
  | BByte Int
  | BWord16BE Int
  | BWord32BE Int
  | BWord64BE Int
  | BBytes S.ByteString
  | BAppend Builder Builder

instance Semigroup Builder where
  BEmpty <> b = b
  a <> b = BAppend a b

instance Monoid Builder where
  mempty = BEmpty

byteString :: S.ByteString -> Builder
byteString b = if S.length b == 0 then BEmpty else BBytes b

word8 :: Word8 -> Builder
word8 w = BByte (w .&. 255)

word16BE :: Word16 -> Builder
word16BE = BWord16BE

word32BE :: Word32 -> Builder
word32BE = BWord32BE

word64BE :: Word64 -> Builder
word64BE = BWord64BE

calcLen :: Int -> [Builder] -> Int
calcLen acc [] = acc
calcLen acc (b : rest) = case b of
  BEmpty -> calcLen acc rest
  BByte _ ->
    let acc' = acc + 1
    in prim'seq acc' (calcLen acc' rest)
  BWord16BE _ ->
    let acc' = acc + 2
    in prim'seq acc' (calcLen acc' rest)
  BWord32BE _ ->
    let acc' = acc + 4
    in prim'seq acc' (calcLen acc' rest)
  BWord64BE _ ->
    let acc' = acc + 8
    in prim'seq acc' (calcLen acc' rest)
  BBytes bs ->
    let acc' = acc + S.length bs
    in prim'seq acc' (calcLen acc' rest)
  BAppend x y -> calcLen acc (x : y : rest)

writeBE :: S.ByteString -> Int -> Int -> Int -> ()
writeBE buf off w k =
  if k <= 0
    then ()
    else
      let shiftAmt = (k - 1) * 8
          b = shiftR w shiftAmt .&. 255
          off' = off + 1
          k' = k - 1
      in prim'seq off' (prim'seq k' (prim'seq (prim'runIO (S.pokeByte buf off b)) (writeBE buf off' w k')))

writeChunks :: S.ByteString -> Int -> [Builder] -> ()
writeChunks _ _ [] = ()
writeChunks buf off (b : rest) = case b of
  BEmpty -> writeChunks buf off rest
  BByte x ->
    let off' = off + 1
    in prim'seq off' (prim'seq (prim'runIO (S.pokeByte buf off x)) (writeChunks buf off' rest))
  BWord16BE w ->
    let off' = off + 2
    in prim'seq off' (prim'seq (writeBE buf off w 2) (writeChunks buf off' rest))
  BWord32BE w ->
    let off' = off + 4
    in prim'seq off' (prim'seq (writeBE buf off w 4) (writeChunks buf off' rest))
  BWord64BE w ->
    let off' = off + 8
    in prim'seq off' (prim'seq (writeBE buf off w 8) (writeChunks buf off' rest))
  BBytes bs ->
    let n = S.length bs
        off' = off + n
    in prim'seq off' (prim'seq (prim'runIO (S.copyBytes buf off bs 0 n)) (writeChunks buf off' rest))
  BAppend x y -> writeChunks buf off (x : y : rest)

toLazyByteString :: Builder -> L.ByteString
toLazyByteString b =
  let total = calcLen 0 [b]
  in L.fromStrict (S.unsafeCreate total (\buf -> prim'seq (writeChunks buf 0 [b]) (return ())))
