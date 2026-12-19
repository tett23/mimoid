-- Strict byte strings (ADR 0049); see Data.ByteString.Internal. `take` and
-- `stripPrefix` copy the bytes they return.
module Data.ByteString
  ( ByteString
  , empty
  , pack
  , unpack
  , length
  , null
  , take
  , drop
  , splitAt
  , isPrefixOf
  , stripPrefix
  , breakSubstring
  ) where

import Prelude hiding (drop, length, null, splitAt, take)
import Data.ByteString.Internal
import Data.String (IsString (..))
import Data.Word (Word8)

empty :: ByteString
empty = pack []

pack :: [Word8] -> ByteString
pack xs = fromBytes xs

unpack :: ByteString -> [Word8]
unpack b = toBytes b

null :: ByteString -> Bool
null b = length b == 0

take :: Int -> ByteString -> ByteString
take n b = slice 0 (max 0 (min n (length b))) b

drop :: Int -> ByteString -> ByteString
drop n b =
  let len = length b
      off = max 0 (min n len)
   in slice off (len - off) b

splitAt :: Int -> ByteString -> (ByteString, ByteString)
splitAt n b = (take n b, drop n b)

isPrefixOf :: ByteString -> ByteString -> Bool
isPrefixOf p b =
  let n = length p
      m = length b
  in n <= m && samePrefix n 0
  where
    samePrefix n i = i >= n || (unsafeIndex p i == unsafeIndex b i && samePrefix n (i + 1))

stripPrefix :: ByteString -> ByteString -> Maybe ByteString
stripPrefix p b =
  let n = length p
      m = length b
  in if isPrefixOf p b
       then Just (slice n (m - n) b)
       else Nothing

breakSubstring :: ByteString -> ByteString -> (ByteString, ByteString)
breakSubstring needle haystack =
  let n = length needle
      m = length haystack
  in if n == 0
       then (empty, haystack)
       else if n > m
         then (haystack, empty)
         else go n m 0
  where
    go n m i
      | i + n > m = (haystack, empty)
      | matchAt n i 0 = (slice 0 i haystack, slice i (m - i) haystack)
      | otherwise = go n m (i + 1)
    matchAt n i j
      | j >= n = True
      | unsafeIndex needle j == unsafeIndex haystack (i + j) = matchAt n i (j + 1)
      | otherwise = False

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
