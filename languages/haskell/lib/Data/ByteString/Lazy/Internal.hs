{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE TypeFamilies #-}
{-# LANGUAGE NoMonoLocalBinds #-}
-- Lazy byte strings (ADR 0198): the chunks of a byte string, of which none is empty. After
-- Data.ByteString.Lazy.Internal of bytestring 0.12.2.0 (see NOTICE), with the same sizes of
-- the chunks.
module Data.ByteString.Lazy.Internal
  ( ByteString (..)
  , LazyByteString
  , chunk
  , packBytes
  , packChars
  , unpackBytes
  , unpackChars
  , fromStrict
  , toStrict
  , foldrChunks
  , foldlChunks
  , invariant
  , checkInvariant
  , defaultChunkSize
  , smallChunkSize
  , chunkOverhead
  ) where

import Prelude hiding (concat)
import qualified Data.ByteString.Internal as S
import Data.String (IsString (..))
import Data.Word (Word8)
import GHC.IsList (IsList (..))

data ByteString = Empty | Chunk !S.ByteString ByteString

type LazyByteString = ByteString

instance Eq  ByteString where
    (==)    = eq

instance Ord ByteString where
    compare = cmp

instance Semigroup ByteString where
    (<>)    = append
    stimes  = times

instance Monoid ByteString where
    mempty  = Empty
    mconcat = concat

instance Show ByteString where
    showsPrec p ps r = showsPrec p (unpackChars ps) r

instance Read ByteString where
    readsPrec p str = [ (packChars x, y) | (x, y) <- readsPrec p str ]

instance IsList ByteString where
  type Item ByteString = Word8
  fromList = packBytes
  toList   = unpackBytes

instance IsString ByteString where
    fromString = packChars

packBytes :: [Word8] -> ByteString
packBytes cs0 =
    packChunks 32 cs0
  where
    packChunks n cs = case S.packUptoLenBytes n cs of
      (bs, [])  -> chunk bs Empty
      (bs, cs') -> Chunk bs (packChunks (min (n * 2) smallChunkSize) cs')

packChars :: [Char] -> ByteString
packChars cs0 = packChunks 32 cs0
  where
    packChunks n cs = case S.packUptoLenChars n cs of
      (bs, [])  -> chunk bs Empty
      (bs, cs') -> Chunk bs (packChunks (min (n * 2) smallChunkSize) cs')

unpackBytes :: ByteString -> [Word8]
unpackBytes Empty        = []
unpackBytes (Chunk c cs) = S.unpackAppendBytesLazy c (unpackBytes cs)

unpackChars :: ByteString -> [Char]
unpackChars Empty        = []
unpackChars (Chunk c cs) = S.unpackAppendCharsLazy c (unpackChars cs)

invariant :: ByteString -> Bool
invariant Empty                     = True
invariant (Chunk c cs) = S.length c > 0 && invariant cs

checkInvariant :: ByteString -> ByteString
checkInvariant Empty = Empty
checkInvariant (Chunk c cs)
    | S.length c > 0 = Chunk c (checkInvariant cs)
    | otherwise = error $ "Data.ByteString.Lazy: invariant violation:"
               ++ show (Chunk c cs)

chunk :: S.StrictByteString -> ByteString -> ByteString
chunk c cs = if S.length c == 0 then cs else Chunk c cs

foldrChunks :: (S.StrictByteString -> a -> a) -> a -> ByteString -> a
foldrChunks f z = go
  where go Empty        = z
        go (Chunk c cs) = f c (go cs)

foldlChunks :: (a -> S.StrictByteString -> a) -> a -> ByteString -> a
foldlChunks f = go
  where go !a Empty        = a
        go !a (Chunk c cs) = go (f a c) cs

defaultChunkSize :: Int
defaultChunkSize = 32 * k - chunkOverhead
   where k = 1024

smallChunkSize :: Int
smallChunkSize = 4 * k - chunkOverhead
   where k = 1024

chunkOverhead :: Int
chunkOverhead = 16

-- The chunks of the two are cut at the same places.
eq :: ByteString -> ByteString -> Bool
eq Empty Empty = True
eq (Chunk a as) (Chunk b bs) =
  let n = min (S.length a) (S.length b)
  in S.slice 0 n a == S.slice 0 n b && eq (rest n a as) (rest n b bs)
eq _ _ = False

cmp :: ByteString -> ByteString -> Ordering
cmp Empty Empty = EQ
cmp Empty _ = LT
cmp _ Empty = GT
cmp (Chunk a as) (Chunk b bs) =
  let n = min (S.length a) (S.length b)
  in case compare (S.slice 0 n a) (S.slice 0 n b) of
       EQ -> cmp (rest n a as) (rest n b bs)
       other -> other

-- What follows `n` bytes of the chunk.
rest :: Int -> S.ByteString -> ByteString -> ByteString
rest n c cs = chunk (S.slice n (S.length c - n) c) cs

append :: ByteString -> ByteString -> ByteString
append xs ys = foldrChunks Chunk ys xs

concat :: [ByteString] -> ByteString
concat = to
  where
    go Empty        css = to css
    go (Chunk c cs) css = Chunk c (go cs css)
    to []               = Empty
    to (cs:css)         = go cs css

times :: Integral a => a -> ByteString -> ByteString
times 0 _ = Empty
times n lbs0
  | n < 0 = error "stimes: non-negative multiplier expected"
  | otherwise = case lbs0 of
    Empty -> Empty
    Chunk bs lbs -> Chunk bs (go lbs)
  where
    go Empty = times (n-1) lbs0
    go (Chunk c cs) = Chunk c (go cs)

fromStrict :: S.StrictByteString -> LazyByteString
fromStrict b = chunk b Empty

toStrict :: LazyByteString -> S.StrictByteString
toStrict = mconcat . foldrChunks (:) []
