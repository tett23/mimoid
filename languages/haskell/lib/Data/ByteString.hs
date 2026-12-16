-- Strict byte strings (ADR 0049); see Data.ByteString.Internal. `take` and
-- `stripPrefix` copy the bytes they return.
module Data.ByteString (ByteString, pack, unpack, length, take, stripPrefix) where

import Prelude hiding (length, take)
import Data.ByteString.Internal
import Data.Word (Word8)

pack :: [Word8] -> ByteString
pack xs = fromBytes xs

unpack :: ByteString -> [Word8]
unpack b = toBytes b

take :: Int -> ByteString -> ByteString
take n b = slice 0 (max 0 (min n (length b))) b

stripPrefix :: ByteString -> ByteString -> Maybe ByteString
stripPrefix p b =
  let n = length p
      m = length b
  in if n <= m && samePrefix 0
       then Just (slice n (m - n) b)
       else Nothing
  where
    samePrefix i = i >= length p || (unsafeIndex p i == unsafeIndex b i && samePrefix (i + 1))

slice :: Int -> Int -> ByteString -> ByteString
slice from n b = unsafeCreate n (\d -> copyBytes d 0 b from n)

instance Eq ByteString where
  a == b = length a == length b && unpack a == unpack b

instance Ord ByteString where
  compare a b = compare (unpack a) (unpack b)

instance Show ByteString where
  showsPrec d b = showsPrec d (map prim'chr (unpack b))
