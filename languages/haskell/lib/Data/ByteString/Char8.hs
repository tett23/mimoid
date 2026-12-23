{-# LANGUAGE CPP #-}
-- Strict ByteStrings with Char8 (ISO-8859-1) operations (ADR 0135).
module Data.ByteString.Char8
  ( ByteString
  , empty
  , null
  , length
  , pack
  , unpack
  , singleton
  , cons
  , snoc
  , head
  , tail
  , take
  , drop
  , lines
  , unlines
  , words
  , filter
  , break
  , span
  , split
  , all
  , any
  , map
  , elem
  , notElem
  , stripPrefix
  , breakSubstring
  , fromStrict
  , hGetSome
  , hPut
  , isPrefixOf
  , readFile
  , splitAt
  , toStrict
#ifdef MIMOID_FFI
  , packCString
  , packCStringLen
  , useAsCString
  , useAsCStringLen
#endif
  ) where

import Data.ByteString.Lazy (fromStrict, toStrict)
import Prelude hiding (splitAt, null, length, head, tail, take, drop, lines, unlines, words, filter, break, span, all, any, map, elem, notElem)
import qualified Prelude as P
import Data.Bits ((.&.))
import Data.ByteString (ByteString, breakSubstring, hGetSome, hPut, isPrefixOf, readFile, splitAt, tail)
import qualified Data.ByteString as BS
#ifdef MIMOID_FFI
import Data.ByteString.CString (packCString, packCStringLen, useAsCString, useAsCStringLen)
#endif
import Data.ByteString.Internal (empty, copyBytes, fromBytes, toBytes, unsafeCreate, unsafeIndex)
import qualified Data.ByteString.Internal as BSI
import Data.Char (isSpace, ord)

infixr 5 `cons`
infixl 5 `snoc`

null :: ByteString -> Bool
null b = BSI.length b <= 0

length :: ByteString -> Int
length = BSI.length

pack :: String -> ByteString
pack s = fromBytes (P.map ord s)

unpack :: ByteString -> String
unpack b = P.map prim'chr (toBytes b)

singleton :: Char -> ByteString
singleton c = pack [c]

cons :: Char -> ByteString -> ByteString
cons c b =
  let n = BSI.length b
      w = ord c .&. 255
  in unsafeCreate (n + 1) (\d -> BSI.pokeByte d 0 w >> copyBytes d 1 b 0 n)

snoc :: ByteString -> Char -> ByteString
snoc b c =
  let n = BSI.length b
      w = ord c .&. 255
  in unsafeCreate (n + 1) (\d -> copyBytes d 0 b 0 n >> BSI.pokeByte d n w)

head :: ByteString -> Char
head b =
  if null b
    then error "Data.ByteString.Char8.head: empty ByteString"
    else prim'chr (unsafeIndex b 0)

take :: Int -> ByteString -> ByteString
take = BS.take

drop :: Int -> ByteString -> ByteString
drop n b =
  let len = BSI.length b
      k = max 0 (min n len)
  in slice k (len - k) b

slice :: Int -> Int -> ByteString -> ByteString
slice from n b = unsafeCreate n (\d -> copyBytes d 0 b from n)

lines :: ByteString -> [ByteString]
lines b
  | null b = []
  | otherwise =
      let (l, rest) = break (== '\n') b
      in if null rest
           then [l]
           else l : lines (drop 1 rest)

unlines :: [ByteString] -> ByteString
unlines [] = empty
unlines (x:xs) = fromBytes (toBytes x ++ [10] ++ toBytes (unlines xs))

words :: ByteString -> [ByteString]
words b = case dropWhileBytes isSpace b of
  rest | null rest -> []
       | otherwise ->
           let (w, rest') = break isSpace rest
           in w : words rest'

dropWhileBytes :: (Char -> Bool) -> ByteString -> ByteString
dropWhileBytes p b =
  let n = BSI.length b
      go i
        | i >= n = empty
        | p (prim'chr (unsafeIndex b i)) = go (i + 1)
        | otherwise = slice i (n - i) b
  in go 0

filter :: (Char -> Bool) -> ByteString -> ByteString
filter p b = fromBytes (P.filter (\w -> p (prim'chr w)) (toBytes b))

break :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
break p b =
  let n = BSI.length b
      go i
        | i >= n = (b, empty)
        | p (prim'chr (unsafeIndex b i)) = (slice 0 i b, slice i (n - i) b)
        | otherwise = go (i + 1)
  in go 0

span :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
span p = break (not . p)

split :: Char -> ByteString -> [ByteString]
split c b
  | null b = []
  | otherwise = splitLoop b
  where
    splitLoop cur =
      let (h, t) = break (== c) cur
      in if null t
           then [h]
           else h : splitLoop (drop 1 t)

all :: (Char -> Bool) -> ByteString -> Bool
all p b =
  let n = BSI.length b
      go i = i >= n || (p (prim'chr (unsafeIndex b i)) && go (i + 1))
  in go 0

any :: (Char -> Bool) -> ByteString -> Bool
any p b =
  let n = BSI.length b
      go i = i < n && (p (prim'chr (unsafeIndex b i)) || go (i + 1))
  in go 0

map :: (Char -> Char) -> ByteString -> ByteString
map f b = pack (P.map f (unpack b))

elem :: Char -> ByteString -> Bool
elem c = any (== c)

notElem :: Char -> ByteString -> Bool
notElem c = all (/= c)

stripPrefix :: ByteString -> ByteString -> Maybe ByteString
stripPrefix = BS.stripPrefix
