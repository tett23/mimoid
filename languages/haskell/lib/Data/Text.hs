{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE PatternSynonyms #-}
{-# LANGUAGE ViewPatterns #-}
{-# LANGUAGE TypeFamilies #-}
{-# LANGUAGE NoMonoLocalBinds #-}
-- Text (ADR 0049, ADR 0069, ADR 0198). A part of a text shares its bytes. The functions and the
-- texts of the errors are those of text 2.1.3.
module Data.Text
  ( Text
  , StrictText
  , pack
  , unpack
  , pattern Empty
  , singleton
  , empty
  , isAscii
  , cons
  , snoc
  , append
  , uncons
  , unsnoc
  , head
  , last
  , tail
  , init
  , null
  , length
  , compareLength
  , copy
  , measureOff
  , map
  , intercalate
  , intersperse
  , transpose
  , reverse
  , replace
  , toCaseFold
  , toLower
  , toUpper
  , toTitle
  , justifyLeft
  , justifyRight
  , center
  , foldl
  , foldl'
  , foldl1
  , foldl1'
  , foldr
  , foldr'
  , foldr1
  , foldlM'
  , concat
  , concatMap
  , any
  , all
  , maximum
  , minimum
  , scanl
  , scanl1
  , scanr
  , scanr1
  , mapAccumL
  , mapAccumR
  , replicate
  , unfoldr
  , unfoldrN
  , take
  , takeEnd
  , drop
  , dropEnd
  , takeWhile
  , takeWhileEnd
  , dropWhile
  , dropWhileEnd
  , dropAround
  , strip
  , stripStart
  , stripEnd
  , splitAt
  , breakOn
  , breakOnEnd
  , break
  , span
  , spanM
  , spanEndM
  , group
  , groupBy
  , inits
  , initsNE
  , tails
  , tailsNE
  , splitOn
  , split
  , chunksOf
  , lines
  , words
  , unlines
  , unwords
  , isPrefixOf
  , isSuffixOf
  , isInfixOf
  , stripPrefix
  , stripSuffix
  , commonPrefixes
  , filter
  , breakOnAll
  , find
  , elem
  , partition
  , index
  , findIndex
  , count
  , zip
  , zipWith
  , show
  ) where

import Prelude hiding
  ( reverse, head, tail, last, init, map, concat, any, take, drop, splitAt, takeWhile
  , dropWhile, span, break, filter, all, concatMap, scanl, scanl1, scanr, scanr1
  , replicate, zip, zipWith, elem, foldl, foldl', foldl1, foldr, foldr1, length, null
  , maximum, minimum, lines, unlines, words, unwords, show
  )
import qualified Prelude as P
import Data.Bits ((.&.))
import qualified Data.Char as C
import qualified Data.List as L
import Data.Text.Array (Array, byteAt)
import Data.Text.Internal
import Data.Text.Internal.CaseMapping

infixr 5 `cons`

null :: Text -> Bool
null (Text _ _ len) = len <= 0

unpack :: Text -> String
unpack (Text a off len) = go off
  where
    end = off + len
    go i = if i >= end then [] else case decodeAt a i of (c, d) -> c : go (i + d)

concatMap :: (Char -> Text) -> Text -> Text
concatMap f t = concatTexts (P.map f (unpack t))

length :: Text -> Int
length (Text a off len) = textLenFrom a (off + len) off 0

textLenFrom :: Array -> Int -> Int -> Int -> Int
textLenFrom a end i n
  | i >= end = n
  | byteAt a i .&. 192 == 128 =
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
      | byteAt a (offA + i) == byteAt b (offB + i) = go (i + 1)
      | otherwise = False

isSuffixOf :: Text -> Text -> Bool
isSuffixOf (Text a offA lenA) (Text b offB lenB)
  | lenA > lenB = False
  | otherwise = go 0
  where
    startB = offB + (lenB - lenA)
    go i
      | i >= lenA = True
      | byteAt a (offA + i) == byteAt b (startB + i) = go (i + 1)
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
  | lenS == 0 = emptyError "splitOn"
  | otherwise = go 0 0
  where
    go start i
      | i + lenS > lenH = [slice start (lenH - start) src]
      | isPrefixOf sep (slice i (lenH - i) src) =
          slice start (i - start) src : go (i + lenS) (i + lenS)
      | otherwise = go start (i + 1)

map :: (Char -> Char) -> Text -> Text
map f t = pack (P.map f (unpack t))

cons :: Char -> Text -> Text
cons c t = append (singleton c) t

head :: Text -> Char
head (Text a off len)
  | len <= 0 = error "Data.Text.Internal.Fusion.Common.head: Empty stream"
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
  | lenN == 0 = emptyError "breakOn"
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
  | lenN == 0 = emptyError "breakOn"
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
  | lenN == 0 = emptyError "count"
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
      | byteAt a (off + j) .&. 192 == 128 = go (j - 1)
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

take :: Int -> Text -> Text
take n t@(Text a off len)
  | n <= 0 = empty
  | otherwise = slice 0 (advanceChars a off len n 0) t

-- The empty text, as a pattern.
pattern Empty :: Text
pattern Empty <- (null -> True)
  where
    Empty = empty

copy :: Text -> Text
copy t = concatTexts [t]

show :: Show a => a -> Text
show x = pack (P.show x)

snoc :: Text -> Char -> Text
snoc t c = append t (singleton c)

last :: Text -> Char
last t = maybe (emptyError "last") snd (unsnoc t)

tail :: Text -> Text
tail t = maybe (emptyError "tail") snd (uncons t)

init :: Text -> Text
init t = maybe (emptyError "init") fst (unsnoc t)

unsnoc :: Text -> Maybe (Text, Char)
unsnoc t@(Text a off len)
  | len <= 0 = Nothing
  | otherwise =
      let i = retreatChars a off 1 len
      in Just (slice 0 i t, fst (decodeAt a (off + i)))

-- The number of bytes of `n` characters, or the number of characters less than 0 if there are
-- fewer.
measureOff :: Int -> Text -> Int
measureOff n t@(Text a off len)
  | n <= 0 || len <= 0 = 0
  | otherwise =
      let k = length t
      in if k < n then negate k else advanceChars a off len n 0

isAscii :: Text -> Bool
isAscii (Text a off len) = go off
  where
    end = off + len
    go i = i >= end || (byteAt a i < 128 && go (i + 1))

compareLength :: Text -> Int -> Ordering
compareLength t n = compare (length t) n

reverse :: Text -> Text
reverse t = pack (foldl' (flip (:)) [] t)

intersperse :: Char -> Text -> Text
intersperse c t = pack (L.intersperse c (unpack t))

transpose :: [Text] -> [Text]
transpose ts = P.map pack (L.transpose (P.map unpack ts))

replace :: Text -> Text -> Text -> Text
replace needle new t
  | null needle = emptyError "replace"
  | otherwise = intercalate new (splitOn needle t)

replicateChar :: Int -> Char -> Text
replicateChar n c = replicate n (singleton c)

justifyLeft, justifyRight, center :: Int -> Char -> Text -> Text
justifyLeft k c t = append t (replicateChar (k - length t) c)
justifyRight k c t = append (replicateChar (k - length t) c) t
center k c t
  | d <= 0 = t
  | otherwise = concat [replicateChar (d - r) c, t, replicateChar r c]
  where
    d = k - length t
    r = d `quot` 2

foldl :: (a -> Char -> a) -> a -> Text -> a
foldl f z t = P.foldl f z (unpack t)

foldl1, foldl1', foldr1 :: (Char -> Char -> Char) -> Text -> Char
foldl1 f t = maybe (fusionError "foldl1" "Internal error") (\(c, rest) -> foldl f c rest) (uncons t)
foldl1' f t = maybe (fusionError "foldl1" "Internal error") (\(c, rest) -> foldl' f c rest) (uncons t)
foldr1 f t = maybe (fusionError "foldr1" "Internal error") (\(rest, c) -> foldr f c rest) (unsnoc t)

foldr' :: (Char -> a -> a) -> a -> Text -> a
foldr' f z t = foldl' (flip f) z (reverse t)

foldlM' :: Monad m => (a -> Char -> m a) -> a -> Text -> m a
foldlM' f z t = go z (unpack t)
  where
    go acc cs = acc `seq` case cs of
      [] -> return acc
      c : rest -> f acc c >>= \acc' -> go acc' rest

maximum, minimum :: Text -> Char
maximum t = if null t then fusionError "maximum" "Internal error" else foldl1' max t
minimum t = if null t then fusionError "minimum" "Internal error" else foldl1' min t

scanl :: (Char -> Char -> Char) -> Char -> Text -> Text
scanl f z t = pack (P.scanl f z (unpack t))

scanl1 :: (Char -> Char -> Char) -> Text -> Text
scanl1 f t = maybe empty (\(c, rest) -> scanl f c rest) (uncons t)

scanr :: (Char -> Char -> Char) -> Char -> Text -> Text
scanr f z t = pack (P.scanr f z (unpack t))

scanr1 :: (Char -> Char -> Char) -> Text -> Text
scanr1 f t = maybe empty (\(rest, c) -> scanr f c rest) (unsnoc t)

mapAccumL, mapAccumR :: (a -> Char -> (a, Char)) -> a -> Text -> (a, Text)
mapAccumL f z0 t = go z0 [] (unpack t)
  where
    go z done [] = (z, pack (P.reverse done))
    go z done (c : cs) = case f z c of (z', c') -> c' `seq` go z' (c' : done) cs
mapAccumR f z0 t = go z0 [] (unpack (reverse t))
  where
    go z done [] = (z, pack done)
    go z done (c : cs) = case f z c of (z', c') -> c' `seq` go z' (c' : done) cs

unfoldr :: (a -> Maybe (Char, a)) -> a -> Text
unfoldr f x = pack (L.unfoldr f x)

unfoldrN :: Int -> (a -> Maybe (Char, a)) -> a -> Text
unfoldrN n f x = pack (P.take n (L.unfoldr f x))

takeEnd :: Int -> Text -> Text
takeEnd n t@(Text a off len)
  | n <= 0 = empty
  | otherwise = let i = retreatChars a off n len in slice i (len - i) t

dropAround :: (Char -> Bool) -> Text -> Text
dropAround p t = dropWhile p (dropWhileEnd p t)

strip :: Text -> Text
strip = dropAround C.isSpace

breakOnAll :: Text -> Text -> [(Text, Text)]
breakOnAll needle t@(Text _ _ len)
  | null needle = emptyError "breakOnAll"
  | otherwise = [(slice 0 i t, slice i (len - i) t) | i <- indices needle t]

-- Where the needle, which is not empty, starts in the text. The places do not overlap.
indices :: Text -> Text -> [Int]
indices needle@(Text _ _ n) t@(Text _ _ len) = go 0
  where
    go i
      | i + n > len = []
      | isPrefixOf needle (slice i (len - i) t) = i : go (i + n)
      | otherwise = go (i + 1)

spanM, spanEndM :: Monad m => (Char -> m Bool) -> Text -> m (Text, Text)
spanM p t@(Text a off len) = go 0
  where
    go i
      | i >= len = return (t, empty)
      | otherwise = case decodeAt a (off + i) of
          (c, d) -> p c >>= \more ->
            if more then go (i + d) else return (slice 0 i t, slice i (len - i) t)
spanEndM p t@(Text a off len) = go len
  where
    go i
      | i <= 0 = return (empty, t)
      | otherwise =
          let i' = retreatChars a off 1 i
          in p (fst (decodeAt a (off + i'))) >>= \more ->
               if more then go i' else return (slice 0 i t, slice i (len - i) t)

group :: Text -> [Text]
group = groupBy (==)

groupBy :: (Char -> Char -> Bool) -> Text -> [Text]
groupBy same t@(Text _ _ len) = case uncons t of
  Nothing -> []
  Just (c, rest@(Text _ _ n)) ->
    let Text _ _ k = takeWhile (same c) rest
        i = len - n + k
    in slice 0 i t : groupBy same (slice i (len - i) t)

inits, tails :: Text -> [Text]
inits t = case initsNE t of
  x :| xs -> x : xs
tails t = case tailsNE t of
  x :| xs -> x : xs

initsNE, tailsNE :: Text -> NonEmpty Text
initsNE t = empty :| case t of
  Text a off len ->
    let go i
          | i >= len = []
          | otherwise = case decodeAt a (off + i) of (_, d) -> slice 0 (i + d) t : go (i + d)
    in go 0
tailsNE t = case uncons t of
  Nothing -> empty :| []
  Just (_, rest) -> t :| tails rest

chunksOf :: Int -> Text -> [Text]
chunksOf k t = case splitAt k t of
  (a, b) -> if null a then [] else a : chunksOf k b

commonPrefixes :: Text -> Text -> Maybe (Text, Text, Text)
commonPrefixes s@(Text a offA lenA) t@(Text b offB lenB) =
  let n = go 0
  in if n == 0 then Nothing else Just (slice 0 n s, slice n (lenA - n) s, slice n (lenB - n) t)
  where
    go i
      | i >= lenA || i >= lenB = i
      | otherwise = case decodeAt a (offA + i) of
          (c, d) -> if c == fst (decodeAt b (offB + i)) then go (i + d) else i

elem :: Char -> Text -> Bool
elem c = any (== c)

find :: (Char -> Bool) -> Text -> Maybe Char
find p t = L.find p (unpack t)

partition :: (Char -> Bool) -> Text -> (Text, Text)
partition p t = (filter p t, filter (not . p) t)

index :: Text -> Int -> Char
index t n
  | n < 0 = fusionError "index" "Negative index"
  | otherwise = maybe (fusionError "index" "Index too large") fst (uncons (drop n t))

findIndex :: (Char -> Bool) -> Text -> Maybe Int
findIndex p t = go 0 (unpack t)
  where
    go _ [] = Nothing
    go n (c : cs)
      | p c = Just n
      | otherwise = let n' = n + 1 in n' `seq` go n' cs

zip :: Text -> Text -> [(Char, Char)]
zip s t = P.zip (unpack s) (unpack t)

zipWith :: (Char -> Char -> Char) -> Text -> Text -> Text
zipWith f s t = pack (P.zipWith f (unpack s) (unpack t))

toUpper, toLower, toCaseFold, toTitle :: Text -> Text
toUpper = mapCase (\n -> if n >= 97 && n <= 122 then n - 32 else n) upper
toLower = mapCase (\n -> if n >= 65 && n <= 90 then n + 32 else n) lower
toCaseFold = mapCase (\n -> if n >= 65 && n <= 90 then n + 32 else n) folded
-- The first letter after a space is in title case. A character that is not a letter does not
-- begin a word.
toTitle t = pack (go False (unpack t))
  where
    go _ [] = []
    go inWord (c : cs)
      | inWord = lower c ++ go (not (C.isSpace c)) cs
      | otherwise = title c ++ go (C.isAlpha c) cs

-- A text of ASCII characters does not need the tables.
mapCase :: (Int -> Int) -> (Char -> String) -> Text -> Text
mapCase ascii other t
  | isAscii t = fromUtf8Bytes (P.map ascii (utf8Bytes t))
  | otherwise = pack (P.concatMap other (unpack t))

upper, lower, title, folded :: Char -> String
upper = mapped upperRanges upperStrings
lower = mapped lowerRanges lowerStrings
title = mapped titleRanges titleStrings
folded = mapped foldRanges foldStrings

-- The number of `n` digits at byte `i` of a table of Data.Text.Internal.CaseMapping.
tableNumber :: Text -> Int -> Int -> Int
tableNumber (Text a off _) !from !n = go (off + from) (off + from + n) 0
  where
    go !i !end !acc
      | i >= end = acc
      | otherwise =
          let b = byteAt a i
              d = if b > 92 then b - 35 else if b > 34 then b - 34 else b - 33
          in go (i + 1) end (acc * 90 + d)

-- The place of the last record of `size` digits that does not start after the character `n`,
-- which is less than 0 if there is none.
lastBefore :: Text -> Int -> Int -> Int
lastBefore t@(Text _ _ len) !size !n = search 0 (len `quot` size)
  where
    search !low !high
      | low >= high = (low - 1) * size
      | otherwise =
          let middle = (low + high) `quot` 2
          in if tableNumber t (middle * size) 3 <= n
               then search (middle + 1) high
               else search low middle

-- The characters that a character becomes.
mapped :: Text -> Text -> Char -> String
mapped ranges strings c
  | not (hasCase n) = [c]
  | i >= 0, from `rem` step == 0, from `quot` step < tableNumber ranges (i + 3) 2 =
      [prim'chr (n + tableNumber ranges (i + 6) 3 - 364500)]
  | k >= 0, tableNumber strings k 3 == n =
      [prim'chr x | d <- [3, 6, 9], x <- [tableNumber strings (k + d) 3], x /= 0]
  | otherwise = [c]
  where
    n = prim'ord c
    i = lastBefore ranges 9 n
    k = lastBefore strings 12 n
    from = n - tableNumber ranges i 3
    step = tableNumber ranges (i + 5) 1

emptyError :: String -> a
emptyError name = error ("Data.Text." ++ name ++ ": empty input")

fusionError :: String -> String -> a
fusionError name message =
  error ("Data.Text.Internal.Fusion.Common." ++ name ++ ": " ++ message)
