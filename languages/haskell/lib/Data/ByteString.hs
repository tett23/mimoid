-- Strict byte strings (ADR 0049); see Data.ByteString.Internal. `take` and
-- `stripPrefix` copy the bytes they return.
module Data.ByteString (ByteString, empty, pack, unpack, length, take, drop, stripPrefix) where

import Prelude hiding (drop, length, take)
import Data.ByteString.Internal
import Data.String (IsString (..))
import Data.Word (Word8)

empty :: ByteString
empty = pack []

pack :: [Word8] -> ByteString
pack xs = fromBytes xs

unpack :: ByteString -> [Word8]
unpack b = toBytes b

take :: Int -> ByteString -> ByteString
take n b = slice 0 (max 0 (min n (length b))) b

drop :: Int -> ByteString -> ByteString
drop n b =
  let len = length b
      off = max 0 (min n len)
   in slice off (len - off) b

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

instance Semigroup ByteString where
  a <> b =
    let la = length a
        lb = length b
     in if la == 0
          then b
          else if lb == 0
            then a
            else unsafeCreate (la + lb) (\d -> copyBytes d 0 a 0 la >> copyBytes d la b 0 lb)

instance Monoid ByteString where
  mempty = empty

instance IsString ByteString where
  fromString s = fromBytes (map prim'ord s)
