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
import Data.Text.Array (fromByteString, toByteString)
import Data.Text.Encoding.Error (UnicodeException (..))
import Data.Text.Internal

-- The state after a chunk that ends inside a character: its bytes so far.
data Utf8State = Utf8State [Int]

encodeUtf8 :: Text -> B.ByteString
encodeUtf8 (Text a off len) =
  let b = toByteString a
   in if off == 0 && len == B.length b
        then b
        else B.unsafeCreate len (\d -> B.copyBytes d 0 b off len)

encodeUtf8Builder :: Text -> BB.Builder
encodeUtf8Builder t = BB.byteString (encodeUtf8 t)

decodeUtf8' :: B.ByteString -> Either UnicodeException Text
decodeUtf8' b =
  let n = B.length b
  in case validPrefix b 0 of
       (k, _) | k == n -> Right (Text (fromByteString b) 0 n)
       (k, _) -> Left (DecodeError "Data.Text.Encoding: Invalid UTF-8 stream" (Just (fromIntegral (B.unsafeIndex b k))))

-- Each maximal subpart of an ill-formed sequence becomes U+FFFD.
decodeUtf8Lenient :: B.ByteString -> Text
decodeUtf8Lenient b = fromUtf8Bytes (go 0)
  where
    n = B.length b
    go i
      | i >= n = []
      | otherwise = case step b i of
          Good k -> copy i k (go (i + k))
          Bad k -> 239 : 191 : 189 : go (i + k)
          Short -> [239, 191, 189]
    copy i k rest = if k <= 0 then rest else B.unsafeIndex b i : copy (i + 1) (k - 1) rest

-- The length of the longest well-formed prefix, and the state when the rest is the
-- start of a character that the chunk cuts off.
validateUtf8Chunk :: B.ByteString -> (Int, Maybe Utf8State)
validateUtf8Chunk b = case validPrefix b 0 of
  (k, True) -> (k, Just (Utf8State (drop k (B.toBytes b))))
  (k, False) -> (k, if k == B.length b then Just (Utf8State []) else Nothing)

-- The end of the well-formed bytes from `i`, and whether the bytes after it are the
-- start of a character cut off at the end.
validPrefix :: B.ByteString -> Int -> (Int, Bool)
validPrefix b i =
  if i >= B.length b
    then (i, False)
    else case step b i of
      Good k -> validPrefix b (i + k)
      Bad _ -> (i, False)
      Short -> (i, True)

data Step = Good Int | Bad Int | Short

-- The character at byte `i`: well formed of `k` bytes, ill formed with a maximal
-- subpart of `k` bytes, or cut off by the end of the bytes.
step :: B.ByteString -> Int -> Step
step b i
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
    n = B.length b
    b0 = B.unsafeIndex b i
    conts k [] = Good k
    conts k ((lo, hi) : rest)
      | i + k >= n = Short
      | otherwise =
          let x = B.unsafeIndex b (i + k)
          in if x >= lo && x <= hi then conts (k + 1) rest else Bad k
