-- Text (ADR 0049, ADR 0069).
module Data.Text
  ( Text
  , empty
  , null
  , append
  , pack
  , unpack
  , singleton
  , length
  , uncons
  , break
  , concat
  , concatMap
  , intercalate
  , replicate
  , unlines
  , foldl'
  , isInfixOf
  , isPrefixOf
  , isSuffixOf
  , splitOn
  , strip
  , toLower
  , toUpper
  , replace
  , all
  , any
  , breakOn
  , breakOnEnd
  , cons
  , count
  , drop
  , dropEnd
  , dropWhile
  , dropWhileEnd
  , filter
  , foldr
  , head
  , lines
  , map
  , span
  , split
  , splitAt
  , stripEnd
  , stripPrefix
  , stripStart
  , stripSuffix
  , take
  , takeWhile
  , takeWhileEnd
  , unwords
  , words
  ) where

import Prelude hiding
  ( null, length, break, concat, concatMap, replicate, unlines, foldl'
  , all, any, drop, dropWhile, filter, foldr, head, lines, map, span, splitAt
  , take, takeWhile, unwords, words
  )
import qualified Prelude as P
import Data.Bits ((.&.))
import qualified Data.Char as C
import Data.String (IsString (..))
import Data.Text.Array (Array, unsafeIndex)
import Data.Text.Internal

null :: Text -> Bool
null (Text _ _ len) = len <= 0

append :: Text -> Text -> Text
append a b = concatTexts [a, b]

pack :: String -> Text
pack s = fromUtf8Bytes (P.foldr encodeChar [] s)

unpack :: Text -> String
unpack (Text a off len) = go off
  where
    end = off + len
    go i = if i >= end then [] else case decodeAt a i of (c, d) -> c : go (i + d)

singleton :: Char -> Text
singleton c = pack [c]

concatMap :: (Char -> Text) -> Text -> Text
concatMap f t = concatTexts (P.map f (unpack t))

length :: Text -> Int
length (Text a off len) = textLenFrom a (off + len) off 0

textLenFrom :: Array -> Int -> Int -> Int -> Int
textLenFrom a end i n
  | i >= end = n
  | unsafeIndex a i .&. 192 == 128 =
      let i' = i + 1 in prim'seq i' (textLenFrom a end i' n)
  | otherwise =
      let i' = i + 1
          n' = n + 1
      in prim'seq i' (prim'seq n' (textLenFrom a end i' n'))

uncons :: Text -> Maybe (Char, Text)
uncons t@(Text a off len) =
  if len <= 0
    then Nothing
    else case decodeAt a off of (c, d) -> Just (c, slice d (len - d) t)

break :: (Char -> Bool) -> Text -> (Text, Text)
break p t@(Text a off len) = go 0
  where
    go i
      | i >= len = (t, slice len 0 t)
      | otherwise = case decodeAt a (off + i) of
          (c, d) -> if p c then (slice 0 i t, slice i (len - i) t) else go (i + d)

concat :: [Text] -> Text
concat ts = concatTexts ts

intercalate :: Text -> [Text] -> Text
intercalate sep ts = intercalateTexts sep ts

replicate :: Int -> Text -> Text
replicate n t = concatTexts (P.replicate n t)

unlines :: [Text] -> Text
unlines ts = unlinesTexts (pack "\n") ts

foldl' :: (a -> Char -> a) -> a -> Text -> a
foldl' f z (Text a off len) = go off z
  where
    end = off + len
    go i acc =
      if i >= end
        then acc
        else case decodeAt a i of (c, d) -> let acc' = f acc c in prim'seq acc' (go (i + d) acc')

isPrefixOf :: Text -> Text -> Bool
isPrefixOf (Text a offA lenA) (Text b offB lenB)
  | lenA > lenB = False
  | otherwise = go 0
  where
    go i
      | i >= lenA = True
      | unsafeIndex a (offA + i) == unsafeIndex b (offB + i) = go (i + 1)
      | otherwise = False

isSuffixOf :: Text -> Text -> Bool
isSuffixOf (Text a offA lenA) (Text b offB lenB)
  | lenA > lenB = False
  | otherwise = go 0
  where
    startB = offB + (lenB - lenA)
    go i
      | i >= lenA = True
      | unsafeIndex a (offA + i) == unsafeIndex b (startB + i) = go (i + 1)
      | otherwise = False

isInfixOf :: Text -> Text -> Bool
isInfixOf needle@(Text _ _ lenN) haystack@(Text _ _ lenH)
  | lenN == 0 = True
  | lenN > lenH = False
  | otherwise = go 0
  where
    go i
      | i + lenN > lenH = False
      | isPrefixOf needle (slice i (lenH - i) haystack) = True
      | otherwise = go (i + 1)

splitOn :: Text -> Text -> [Text]
splitOn sep@(Text _ _ lenS) src@(Text _ _ lenH)
  | lenS == 0 = error "Data.Text.splitOn: empty separator"
  | otherwise = go 0 0
  where
    go start i
      | i + lenS > lenH = [slice start (lenH - start) src]
      | isPrefixOf sep (slice i (lenH - i) src) =
          slice start (i - start) src : go (i + lenS) (i + lenS)
      | otherwise = go start (i + 1)

replace :: Text -> Text -> Text -> Text
replace needle replacement haystack = intercalate replacement (splitOn needle haystack)

strip :: Text -> Text
strip t = pack (reverse (P.dropWhile C.isSpace (reverse (P.dropWhile C.isSpace (unpack t)))))

toLower :: Text -> Text
toLower t = pack (P.map C.toLower (unpack t))

toUpper :: Text -> Text
toUpper t = pack (P.map C.toUpper (unpack t))

map :: (Char -> Char) -> Text -> Text
map f t = pack (P.map f (unpack t))

cons :: Char -> Text -> Text
cons c t = append (singleton c) t

head :: Text -> Char
head (Text a off len)
  | len <= 0 = error "Data.Text.head: empty Text"
  | otherwise = case decodeAt a off of (c, _) -> c

foldr :: (Char -> b -> b) -> b -> Text -> b
foldr f z (Text a off len) = go off
  where
    end = off + len
    go i
      | i >= end = z
      | otherwise = case decodeAt a i of (c, d) -> f c (go (i + d))

all :: (Char -> Bool) -> Text -> Bool
all p (Text a off len) = go off
  where
    end = off + len
    go i
      | i >= end = True
      | otherwise = case decodeAt a i of (c, d) -> p c && go (i + d)

any :: (Char -> Bool) -> Text -> Bool
any p (Text a off len) = go off
  where
    end = off + len
    go i
      | i >= end = False
      | otherwise = case decodeAt a i of (c, d) -> p c || go (i + d)

filter :: (Char -> Bool) -> Text -> Text
filter p (Text a off len) = fromUtf8Bytes (go off)
  where
    end = off + len
    go i
      | i >= end = []
      | otherwise = case decodeAt a i of
          (c, d) -> if p c then encodeChar c (go (i + d)) else go (i + d)

take :: Int -> Text -> Text
take n t@(Text a off len)
  | n <= 0 = empty
  | otherwise = slice 0 (advanceChars a off len n 0) t

drop :: Int -> Text -> Text
drop n t@(Text a off len)
  | n <= 0 = t
  | otherwise =
      let i = advanceChars a off len n 0
      in slice i (len - i) t

splitAt :: Int -> Text -> (Text, Text)
splitAt n t@(Text a off len)
  | n <= 0 = (empty, t)
  | otherwise =
      let i = advanceChars a off len n 0
      in (slice 0 i t, slice i (len - i) t)

dropEnd :: Int -> Text -> Text
dropEnd n t@(Text a off len)
  | n <= 0 = t
  | otherwise = slice 0 (retreatChars a off n len) t

takeWhile :: (Char -> Bool) -> Text -> Text
takeWhile p t@(Text a off len) = slice 0 (scanForwardWhile p a off len 0) t

dropWhile :: (Char -> Bool) -> Text -> Text
dropWhile p t@(Text a off len) =
  let i = scanForwardWhile p a off len 0
  in slice i (len - i) t

span :: (Char -> Bool) -> Text -> (Text, Text)
span p t@(Text a off len) =
  let i = scanForwardWhile p a off len 0
  in (slice 0 i t, slice i (len - i) t)

takeWhileEnd :: (Char -> Bool) -> Text -> Text
takeWhileEnd p t@(Text a off len) =
  let i = scanBackwardWhile p a off len
  in slice i (len - i) t

dropWhileEnd :: (Char -> Bool) -> Text -> Text
dropWhileEnd p t@(Text a off len) = slice 0 (scanBackwardWhile p a off len) t

breakOn :: Text -> Text -> (Text, Text)
breakOn needle@(Text _ _ lenN) haystack@(Text _ _ lenH)
  | lenN == 0 = error "Data.Text.breakOn: empty needle"
  | lenN > lenH = (haystack, empty)
  | otherwise = go 0
  where
    go i
      | i + lenN > lenH = (haystack, empty)
      | isPrefixOf needle (slice i (lenH - i) haystack) =
          (slice 0 i haystack, slice i (lenH - i) haystack)
      | otherwise = go (i + 1)

breakOnEnd :: Text -> Text -> (Text, Text)
breakOnEnd needle@(Text _ _ lenN) haystack@(Text _ _ lenH)
  | lenN == 0 = error "Data.Text.breakOnEnd: empty needle"
  | lenN > lenH = (empty, haystack)
  | otherwise = go (lenH - lenN)
  where
    go i
      | i < 0 = (empty, haystack)
      | isPrefixOf needle (slice i (lenH - i) haystack) =
          let end = i + lenN
          in (slice 0 end haystack, slice end (lenH - end) haystack)
      | otherwise = go (i - 1)

count :: Text -> Text -> Int
count needle@(Text _ _ lenN) haystack@(Text _ _ lenH)
  | lenN == 0 = error "Data.Text.count: empty needle"
  | lenN > lenH = 0
  | otherwise = go 0 0
  where
    go i acc
      | i + lenN > lenH = acc
      | isPrefixOf needle (slice i (lenH - i) haystack) = go (i + lenN) (acc + 1)
      | otherwise = go (i + 1) acc

split :: (Char -> Bool) -> Text -> [Text]
split p t@(Text a off len) = go 0 0
  where
    go start i
      | i >= len = [slice start (len - start) t]
      | otherwise = case decodeAt a (off + i) of
          (c, d) ->
            if p c
              then slice start (i - start) t : go (i + d) (i + d)
              else go start (i + d)

stripPrefix :: Text -> Text -> Maybe Text
stripPrefix p@(Text _ _ lenP) t@(Text _ _ lenT)
  | isPrefixOf p t = Just (slice lenP (lenT - lenP) t)
  | otherwise = Nothing

stripSuffix :: Text -> Text -> Maybe Text
stripSuffix s@(Text _ _ lenS) t@(Text _ _ lenT)
  | isSuffixOf s t = Just (slice 0 (lenT - lenS) t)
  | otherwise = Nothing

stripStart :: Text -> Text
stripStart = dropWhile C.isSpace

stripEnd :: Text -> Text
stripEnd = dropWhileEnd C.isSpace

lines :: Text -> [Text]
lines t
  | null t = []
  | otherwise =
      let (h, rest) = break (== '\n') t
      in h : case uncons rest of
           Nothing -> []
           Just (_, t') -> lines t'

words :: Text -> [Text]
words t =
  let t' = dropWhile C.isSpace t
  in if null t'
       then []
       else let (w, rest) = break C.isSpace t' in w : words rest

unwords :: [Text] -> Text
unwords = intercalate (pack " ")

advanceChars :: Array -> Int -> Int -> Int -> Int -> Int
advanceChars a off len n i
  | n <= 0 || i >= len = i
  | otherwise = case decodeAt a (off + i) of (_, d) -> advanceChars a off len (n - 1) (i + d)

prevCharOffset :: Array -> Int -> Int -> Int
prevCharOffset a off i = go (i - 1)
  where
    go j
      | j <= 0 = 0
      | unsafeIndex a (off + j) .&. 192 == 128 = go (j - 1)
      | otherwise = j

retreatChars :: Array -> Int -> Int -> Int -> Int
retreatChars a off n i
  | n <= 0 || i <= 0 = i
  | otherwise = retreatChars a off (n - 1) (prevCharOffset a off i)

scanForwardWhile :: (Char -> Bool) -> Array -> Int -> Int -> Int -> Int
scanForwardWhile p a off len i
  | i >= len = len
  | otherwise = case decodeAt a (off + i) of
      (c, d) -> if p c then scanForwardWhile p a off len (i + d) else i

scanBackwardWhile :: (Char -> Bool) -> Array -> Int -> Int -> Int
scanBackwardWhile p a off i
  | i <= 0 = 0
  | otherwise =
      let prev = prevCharOffset a off i
      in case decodeAt a (off + prev) of
           (c, _) -> if p c then scanBackwardWhile p a off prev else i

instance Eq Text where
  a == b = lengthBytes a == lengthBytes b && utf8Bytes a == utf8Bytes b

instance Ord Text where
  compare a b = compare (utf8Bytes a) (utf8Bytes b)

instance Show Text where
  showsPrec d t = showsPrec d (unpack t)

instance Semigroup Text where
  a <> b = concatTexts [a, b]

instance Monoid Text where
  mempty = empty

instance IsString Text where
  fromString s = pack s

lengthBytes :: Text -> Int
lengthBytes (Text _ _ len) = len
