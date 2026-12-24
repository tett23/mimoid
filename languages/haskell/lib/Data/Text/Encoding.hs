-- Converting Text to and from UTF-8 byte strings (ADR 0049). Well-formed UTF-8 is that
-- of Table 3-7 of the Unicode Standard: no overlong forms, surrogates, or code points
-- above U+10FFFF.
module Data.Text.Encoding
  ( encodeUtf8
  , encodeUtf8Builder
  , decodeUtf8'
  , decodeUtf8Lenient
  , validateUtf8Chunk
  , Utf8State
  ) where

import qualified Data.ByteString.Builder as BB
import qualified Data.ByteString.Internal as B
import Data.Text.Array (arrayOfBytes, bytesOfArray)
import Data.Text.Encoding.Error (UnicodeException (..))
import Data.Text.Internal

prim'bytesGet :: B.Bytes -> Int -> Int

-- The state after a chunk that ends inside a character: its bytes so far.
data Utf8State = Utf8State [Int]

encodeUtf8 :: Text -> B.ByteString
encodeUtf8 (Text a off len) = B.BytesSlice (bytesOfArray a) off len

encodeUtf8Builder :: Text -> BB.Builder
encodeUtf8Builder t = BB.byteString (encodeUtf8 t)

decodeUtf8' :: B.ByteString -> Either UnicodeException Text
decodeUtf8' b =
  let n = B.length b
  in case validPrefix b of
       -- A text of a part gets its own bytes, so that a short text does not keep long ones.
       (k, _) | k == n -> Right (Text (arrayOfBytes (B.toHostBytes b)) 0 n)
       (k, _) -> Left (DecodeError "Data.Text.Encoding: Invalid UTF-8 stream" (Just (fromIntegral (B.unsafeIndex b k))))

-- Each maximal subpart of an ill-formed sequence becomes U+FFFD.
decodeUtf8Lenient :: B.ByteString -> Text
decodeUtf8Lenient (B.BytesSlice b off n) = fromUtf8Bytes (go off)
  where
    end = off + n
    go i
      | i >= end = []
      | otherwise = case step b end i of
          Good k -> copy i k (go (i + k))
          Bad k -> 239 : 191 : 189 : go (i + k)
          Short -> [239, 191, 189]
    copy i k rest = if k <= 0 then rest else prim'bytesGet b i : copy (i + 1) (k - 1) rest

-- The length of the longest well-formed prefix, and the state when the rest is the
-- start of a character that the chunk cuts off.
validateUtf8Chunk :: B.ByteString -> (Int, Maybe Utf8State)
validateUtf8Chunk b = case validPrefix b of
  (k, True) -> (k, Just (Utf8State (drop k (B.toBytes b))))
  (k, False) -> (k, if k == B.length b then Just (Utf8State []) else Nothing)

-- The number of the well-formed bytes at the start, and whether the bytes after them are
-- the start of a character cut off at the end.
validPrefix :: B.ByteString -> (Int, Bool)
validPrefix (B.BytesSlice b off n) = go off
  where
    end = off + n
    go i =
      if i >= end
        then (i - off, False)
        else case step b end i of
          Good k -> go (i + k)
          Bad _ -> (i - off, False)
          Short -> (i - off, True)

data Step = Good Int | Bad Int | Short

-- The character at byte `i`: well formed of `k` bytes, ill formed with a maximal
-- subpart of `k` bytes, or cut off by `end`, the index after the last byte.
step :: B.Bytes -> Int -> Int -> Step
step b end i
  | b0 < 128 = Good 1
  | b0 >= 194 && b0 <= 223 = conts 1 [(128, 191)]
  | b0 == 224 = conts 1 [(160, 191), (128, 191)]
  | b0 >= 225 && b0 <= 236 = conts 1 [(128, 191), (128, 191)]
  | b0 == 237 = conts 1 [(128, 159), (128, 191)]
  | b0 >= 238 && b0 <= 239 = conts 1 [(128, 191), (128, 191)]
  | b0 == 240 = conts 1 [(144, 191), (128, 191), (128, 191)]
  | b0 >= 241 && b0 <= 243 = conts 1 [(128, 191), (128, 191), (128, 191)]
  | b0 == 244 = conts 1 [(128, 143), (128, 191), (128, 191)]
  | otherwise = Bad 1
  where
    b0 = prim'bytesGet b i
    conts k [] = Good k
    conts k ((lo, hi) : rest)
      | i + k >= end = Short
      | otherwise =
          let x = prim'bytesGet b (i + k)
          in if x >= lo && x <= hi then conts (k + 1) rest else Bad k
