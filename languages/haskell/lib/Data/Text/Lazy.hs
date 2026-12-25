{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE LambdaCase #-}
{-# LANGUAGE PatternSynonyms #-}
{-# LANGUAGE TypeFamilies #-}
{-# LANGUAGE NoMonoLocalBinds #-}
-- Lazy text (ADR 0198): the chunks of a text, of which none is empty. After Data.Text.Lazy of
-- text 2.1.3 (see NOTICE), with the same sizes of the chunks.
module Data.Text.Lazy
  ( Text
  , LazyText
  , pack
  , unpack
  , pattern Empty
  , singleton
  , empty
  , fromChunks
  , toChunks
  , toStrict
  , fromStrict
  , foldrChunks
  , foldlChunks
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
  , repeat
  , replicate
  , cycle
  , iterate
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
  , span
  , spanM
  , spanEndM
  , breakOn
  , breakOnEnd
  , break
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
  , find
  , elem
  , breakOnAll
  , partition
  , index
  , count
  , zip
  , zipWith
  , show
  ) where

import Prelude hiding
  ( reverse, head, tail, last, init, map, concat, any, take, drop, splitAt, takeWhile
  , dropWhile, span, break, filter, all, concatMap, scanl, scanl1, scanr, scanr1
  , replicate, repeat, cycle, iterate, zip, zipWith, elem, foldl, foldl', foldl1, foldr
  , foldr1, length, null, maximum, minimum, lines, unlines, words, unwords, show
  )
import qualified Prelude as P
import Data.Char (isSpace)
import Data.Int (Int64)
import qualified Data.List as L
import Data.String (IsString (..))
import qualified Data.Text as T
import qualified Data.Text.Internal as T
import Data.Text.Internal (safe)
import Data.Text.Internal.Lazy
import GHC.IsList (IsList (..))

infixr 5 `cons`

instance Eq Text where
  (==) = equal

instance Ord Text where
  compare = compareText

compareText :: Text -> Text -> Ordering
compareText Empty Empty = EQ
compareText Empty _     = LT
compareText _     Empty = GT
compareText (Chunk a as) (Chunk b bs) =
  let la = T.lengthBytes a
      lb = T.lengthBytes b
      n = min la lb
  in case compare (T.slice 0 n a) (T.slice 0 n b) of
       EQ -> compareText (chunk (T.slice n (la - n) a) as) (chunk (T.slice n (lb - n) b) bs)
       other -> other

instance Show Text where
    showsPrec p ps r = showsPrec p (unpack ps) r

instance Read Text where
    readsPrec p str = [(pack x,y) | (x,y) <- readsPrec p str]

instance Semigroup Text where
    (<>) = append
    stimes n _ | n < 0 = error "Data.Text.Lazy.stimes: given number is negative!"
    stimes n a =
      let nInt64 = fromIntegral n :: Int64
          len = if n == fromIntegral nInt64 && nInt64 >= 0 then nInt64 else maxBound
      in replicate len a

instance Monoid Text where
    mempty  = empty
    mappend = (<>)
    mconcat = concat

instance IsString Text where
    fromString = pack

instance IsList Text where
    type Item Text = Char
    fromList       = pack
    toList         = unpack

singleton :: Char -> Text
singleton c = Chunk (T.singleton c) Empty

-- As the chunks of a stream in the text package: a chunk is closed when 3 bytes or fewer would
-- be left in it.

pack :: String -> Text
pack [] = Empty
pack s = case T.packChunk defaultChunkSize s of (t, rest) -> chunk t (pack rest)

unpack :: Text -> String
unpack t = foldrChunks (\c rest -> T.unpackOnto c rest) [] t

fromChunks :: [T.Text] -> Text
fromChunks cs = L.foldr chunk Empty cs

toChunks :: Text -> [T.Text]
toChunks cs = foldrChunks (:) [] cs

toStrict :: LazyText -> T.StrictText
toStrict t = T.concat (toChunks t)

fromStrict :: T.StrictText -> LazyText
fromStrict t = chunk t Empty

cons :: Char -> Text -> Text
cons c t = Chunk (T.singleton c) t

snoc :: Text -> Char -> Text
snoc t c = foldrChunks Chunk (singleton c) t

append :: Text -> Text -> Text
append xs ys = foldrChunks Chunk ys xs

uncons :: Text -> Maybe (Char, Text)
uncons Empty        = Nothing
uncons (Chunk t ts) = Just (T.head t, ts')
  where ts' | T.compareLength t 1 == EQ = ts
            | otherwise                 = Chunk (T.tail t) ts

head :: Text -> Char
head t = maybe (fusionError "head" "Empty stream") fst (uncons t)

tail :: Text -> Text
tail (Chunk t ts) = chunk (T.tail t) ts
tail Empty        = emptyError "tail"

init :: Text -> Text
init (Chunk t0 ts0) = go t0 ts0
    where go t (Chunk t' ts) = Chunk t (go t' ts)
          go t Empty         = chunk (T.init t) Empty
init Empty = emptyError "init"

unsnoc :: Text -> Maybe (Text, Char)
unsnoc Empty          = Nothing
unsnoc ts@(Chunk _ _) = Just (init ts, last ts)

null :: Text -> Bool
null Empty = True
null _     = False

last :: Text -> Char
last Empty        = emptyError "last"
last (Chunk t ts) = go t ts
    where go _ (Chunk t' ts') = go t' ts'
          go t' Empty         = T.last t'

length :: Text -> Int64
length = foldlChunks go 0
    where
        go :: Int64 -> T.Text -> Int64
        go l t = l + intToInt64 (T.length t)

compareLength :: Text -> Int64 -> Ordering
compareLength t n
  | n < 0 = GT
  | otherwise = case splitAt n t of
      (a, b) -> if null b then compare (length a) n else GT

map :: (Char -> Char) -> Text -> Text
map f = foldrChunks (Chunk . T.map f) Empty

intercalate :: Text -> [Text] -> Text
intercalate t = concat . L.intersperse t

intersperse :: Char -> Text -> Text
intersperse c t = pack (L.intersperse c (unpack t))

justifyLeft :: Int64 -> Char -> Text -> Text
justifyLeft k c t
    | len >= k  = t
    | otherwise = t `append` replicateChunk (k-len) (T.singleton c)
  where len = length t

justifyRight :: Int64 -> Char -> Text -> Text
justifyRight k c t
    | len >= k  = t
    | otherwise = replicateChunk (k-len) (T.singleton c) `append` t
  where len = length t

center :: Int64 -> Char -> Text -> Text
center k c t
    | len >= k  = t
    | otherwise = replicateChunk l (T.singleton c) `append` t `append` replicateChunk r (T.singleton c)
  where len = length t
        d   = k - len
        r   = d `quot` 2
        l   = d - r

transpose :: [Text] -> [Text]
transpose ts = L.map (\ss -> Chunk (T.pack ss) Empty)
                     (L.transpose (L.map unpack ts))

reverse ::
  Text -> Text
reverse = rev Empty
  where rev a Empty        = a
        rev a (Chunk t ts) = rev (Chunk (T.reverse t) a) ts

replace :: Text
        -> Text
        -> Text
        -> Text
replace s d = intercalate d . splitOn s

toCaseFold :: Text -> Text
toCaseFold = foldrChunks (\chnk acc -> Chunk (T.toCaseFold chnk) acc) Empty

toLower :: Text -> Text
toLower = foldrChunks (\chnk acc -> Chunk (T.toLower chnk) acc) Empty

toUpper :: Text -> Text
toUpper = foldrChunks (\chnk acc -> Chunk (T.toUpper chnk) acc) Empty

toTitle :: Text -> Text
toTitle = foldrChunks (\chnk acc -> Chunk (T.toTitle chnk) acc) Empty

foldl :: (a -> Char -> a) -> a -> Text -> a
foldl f z t = P.foldl f z (unpack t)

foldl' :: (a -> Char -> a) -> a -> Text -> a
foldl' f z t = foldlChunks (T.foldl' f) z t

foldl1 :: (Char -> Char -> Char) -> Text -> Char
foldl1 f t = maybe (fusionError "foldl1" "Internal error") (\(c, rest) -> foldl f c rest) (uncons t)

foldl1' :: (Char -> Char -> Char) -> Text -> Char
foldl1' f t = maybe (fusionError "foldl1" "Internal error") (\(c, rest) -> foldl' f c rest) (uncons t)

foldlM' :: Monad m => (a -> Char -> m a) -> a -> Text -> m a
foldlM' f z t = go z (unpack t)
  where
    go acc cs = acc `seq` case cs of
      [] -> return acc
      c : rest -> f acc c >>= \acc' -> go acc' rest

foldr :: (Char -> a -> a) -> a -> Text -> a
foldr f z t = foldrChunks (\c rest -> T.foldr f rest c) z t

foldr1 :: (Char -> Char -> Char) -> Text -> Char
foldr1 f t = if null t then fusionError "foldr1" "Internal error" else go (unpack t)
  where
    go [c] = c
    go (c : cs) = f c (go cs)

concat :: [Text] -> Text
concat []                    = Empty
concat (Empty : css)         = concat css
concat (Chunk c Empty : css) = Chunk c (concat css)
concat (Chunk c cs : css)    = Chunk c (concat (cs : css))

concatMap :: (Char -> Text) -> Text -> Text
concatMap f = concat . foldr ((:) . f) []

any :: (Char -> Bool) -> Text -> Bool
any p t = P.any (T.any p) (toChunks t)

all :: (Char -> Bool) -> Text -> Bool
all p t = P.all (T.all p) (toChunks t)

maximum :: Text -> Char
maximum t = if null t then fusionError "maximum" "Internal error" else foldl1' max t

minimum :: Text -> Char
minimum t = if null t then fusionError "minimum" "Internal error" else foldl1' min t

isAscii :: Text -> Bool
isAscii = foldrChunks (\chnk acc -> T.isAscii chnk && acc) True

scanl :: (Char -> Char -> Char) -> Char -> Text -> Text
scanl f z t = pack (P.scanl (\a b -> safe (f a b)) z (unpack t))

scanl1 :: (Char -> Char -> Char) -> Text -> Text
scanl1 f t0 = case uncons t0 of
                Nothing -> empty
                Just (t,ts) -> scanl f t ts

scanr :: (Char -> Char -> Char) -> Char -> Text -> Text
scanr f v = reverse . scanl g v . reverse
    where g a b = safe (f b a)

scanr1 :: (Char -> Char -> Char) -> Text -> Text
scanr1 f t | null t    = empty
           | otherwise = scanr f (last t) (init t)

mapAccumL :: (a -> Char -> (a,Char)) -> a -> Text -> (a, Text)
mapAccumL f = go
  where
    go z (Chunk c cs)    = (z'', Chunk c' cs')
        where (z',  c')  = T.mapAccumL f z c
              (z'', cs') = go z' cs
    go z Empty           = (z, Empty)

mapAccumR :: (a -> Char -> (a,Char)) -> a -> Text -> (a, Text)
mapAccumR f = go
  where
    go z (Chunk c cs)   = (z'', Chunk c' cs')
        where (z'', c') = T.mapAccumR f z' c
              (z', cs') = go z cs
    go z Empty          = (z, Empty)

repeat :: Char -> Text
repeat c = let t = Chunk (T.replicate smallChunkSize (T.singleton c)) t
            in t

replicate :: Int64 -> Text -> Text
replicate n
  | n <= 0 = const Empty
  | otherwise = \case
    Empty -> Empty
    Chunk t Empty -> replicateChunk n t
    t -> concat (rep n)
      where
        rep 0 = []
        rep i = t : rep (i - 1)

replicateChunk :: Int64 -> T.Text -> Text
replicateChunk !n !t
  | n <= 0 = Empty
  | otherwise = Chunk headChunk $ P.foldr Chunk Empty (P.replicate (int64ToInt q) normalChunk)
  where
    perChunk = defaultChunkSize `quot` T.lengthBytes t
    normalChunk = T.replicate perChunk t
    (q, r) = n `quotRem` intToInt64 perChunk
    headChunk = T.replicate (int64ToInt r) t

cycle :: Text -> Text
cycle Empty = emptyError "cycle"
cycle t     = let t' = foldrChunks Chunk t' t
               in t'

iterate :: (Char -> Char) -> Char -> Text
iterate f c = let t c' = Chunk (T.singleton c') (t (f c'))
               in t c

unfoldr :: (a -> Maybe (Char,a)) -> a -> Text
unfoldr f s = pack (L.unfoldr f s)

unfoldrN :: Int64 -> (a -> Maybe (Char,a)) -> a -> Text
unfoldrN n f s = pack (P.take (int64ToInt n) (L.unfoldr f s))

take :: Int64 -> Text -> Text
take i _ | i <= 0 = Empty
take i t0         = take' i t0
  where
    take' :: Int64 -> Text -> Text
    take' 0 _            = Empty
    take' _ Empty        = Empty
    take' n (Chunk t@(T.Text arr off _) ts)
        | m <- T.measureOff (int64ToInt n) t =
          if m >= 0
          then fromStrict (T.Text arr off m)
          else Chunk t (take' (n + intToInt64 m) ts)
        | n < l     = Chunk (T.take (int64ToInt n) t) Empty
        | otherwise = Chunk t (take' (n - l) ts)
        where l = intToInt64 (T.length t)

takeEnd :: Int64 -> Text -> Text
takeEnd n t0
    | n <= 0    = empty
    | otherwise = takeChunk n empty . L.reverse . toChunks $ t0
  where
    takeChunk :: Int64 -> Text -> [T.Text] -> Text
    takeChunk _ acc [] = acc
    takeChunk i acc (t:ts)
      | i <= l    = chunk (T.takeEnd (int64ToInt i) t) acc
      | otherwise = takeChunk (i-l) (Chunk t acc) ts
      where l = intToInt64 (T.length t)

drop :: Int64 -> Text -> Text
drop i t0
    | i <= 0    = t0
    | otherwise = drop' i t0
  where
    drop' :: Int64 -> Text -> Text
    drop' 0 ts           = ts
    drop' _ Empty        = Empty
    drop' n (Chunk t@(T.Text arr off len) ts)
        | m <- T.measureOff (int64ToInt n) t =
          if m >= 0
          then chunk (T.Text arr (off + m) (len - m)) ts
          else drop' (n + intToInt64 m) ts
        | n < l     = Chunk (T.drop (int64ToInt n) t) ts
        | otherwise = drop' (n - l) ts
        where l   = intToInt64 (T.length t)

dropEnd :: Int64 -> Text -> Text
dropEnd n t0
    | n <= 0    = t0
    | otherwise = dropChunk n . L.reverse . toChunks $ t0
  where
    dropChunk :: Int64 -> [T.Text] -> Text
    dropChunk _ [] = empty
    dropChunk m (t:ts)
      | m >= l    = dropChunk (m-l) ts
      | otherwise = fromChunks . L.reverse $
                    T.dropEnd (int64ToInt m) t : ts
      where l = intToInt64 (T.length t)

dropWords :: Int64 -> Text -> Text
dropWords i t0
    | i <= 0    = t0
    | otherwise = drop' i t0
  where
    drop' :: Int64 -> Text -> Text
    drop' 0 ts           = ts
    drop' _ Empty        = Empty
    drop' n (Chunk t ts)
        | n < len'  = chunk (T.slice n' (len-n') t) ts
        | otherwise = drop' (n - len') ts
        where len   = T.lengthBytes t
              len'  = intToInt64 len
              n'    = int64ToInt n

takeWhile :: (Char -> Bool) -> Text -> Text
takeWhile p t0 = takeWhile' t0
  where takeWhile' Empty        = Empty
        takeWhile' (Chunk t ts) =
          case T.findIndex (not . p) t of
            Just n | n > 0     -> Chunk (T.take n t) Empty
                   | otherwise -> Empty
            Nothing            -> Chunk t (takeWhile' ts)

takeWhileEnd :: (Char -> Bool) -> Text -> Text
takeWhileEnd p = takeChunk empty . L.reverse . toChunks
  where takeChunk acc []     = acc
        takeChunk acc (t:ts)
          | T.lengthBytes t' < T.lengthBytes t
                             = chunk t' acc
          | otherwise        = takeChunk (Chunk t' acc) ts
          where t' = T.takeWhileEnd p t

dropWhile :: (Char -> Bool) -> Text -> Text
dropWhile p t0 = dropWhile' t0
  where dropWhile' Empty        = Empty
        dropWhile' (Chunk t ts) =
          case T.findIndex (not . p) t of
            Just n  -> Chunk (T.drop n t) ts
            Nothing -> dropWhile' ts

dropWhileEnd :: (Char -> Bool) -> Text -> Text
dropWhileEnd p = go
  where go Empty = Empty
        go (Chunk t Empty) = if T.null t'
                             then Empty
                             else Chunk t' Empty
            where t' = T.dropWhileEnd p t
        go (Chunk t ts) = case go ts of
                            Empty -> go (Chunk t Empty)
                            ts' -> Chunk t ts'

dropAround :: (Char -> Bool) -> Text -> Text
dropAround p = dropWhile p . dropWhileEnd p

stripStart :: Text -> Text
stripStart = dropWhile isSpace

stripEnd :: Text -> Text
stripEnd = dropWhileEnd isSpace

strip :: Text -> Text
strip = dropAround isSpace

splitAt :: Int64 -> Text -> (Text, Text)
splitAt = loop
  where
    loop :: Int64 -> Text -> (Text, Text)
    loop !_ Empty     = (empty, empty)
    loop n t | n <= 0 = (empty, t)
    loop n (Chunk t ts)
         | n < len   = let (t',t'') = T.splitAt (int64ToInt n) t
                       in (Chunk t' Empty, Chunk t'' ts)
         | otherwise = let (ts',ts'') = loop (n - len) ts
                       in (Chunk t ts', ts'')
         where len = intToInt64 (T.length t)

breakOn :: Text -> Text -> (Text, Text)
breakOn pat src
    | null pat  = emptyError "breakOn"
    | otherwise = case indices pat src of
                    []    -> (src, empty)
                    (x:_) -> splitAtWord x src

breakOnEnd :: Text -> Text -> (Text, Text)
breakOnEnd pat src = let (a,b) = breakOn (reverse pat) (reverse src)
                   in  (reverse b, reverse a)

breakOnAll :: Text
           -> Text
           -> [(Text, Text)]
breakOnAll pat src
    | null pat  = emptyError "breakOnAll"
    | otherwise = go 0 empty src (indices pat src)
  where
    go !n p s (x:xs) = let (h, t) = splitAtWord (x-n) s
                           h'      = append p h
                       in (h',t) : go x h' t xs
    go _  _ _ _      = []

break :: (Char -> Bool) -> Text -> (Text, Text)
break p t0 = break' t0
  where break' Empty          = (empty, empty)
        break' c@(Chunk t ts) =
          case T.findIndex p t of
            Nothing      -> let (ts', ts'') = break' ts
                            in (Chunk t ts', ts'')
            Just n | n == 0    -> (Empty, c)
                   | otherwise -> let (a,b) = T.splitAt n t
                                  in (Chunk a Empty, Chunk b ts)

span :: (Char -> Bool) -> Text -> (Text, Text)
span p = break (not . p)

spanM :: Monad m => (Char -> m Bool) -> Text -> m (Text, Text)
spanM p t0 = go t0
  where
    go Empty = pure (empty, empty)
    go (Chunk t ts) = do
        (t1, t2) <- T.spanM p t
        if T.null t2 then go ts >>= \(a, b) -> pure (chunk t a, b)
        else pure (chunk t1 empty, Chunk t2 ts)

spanEndM :: Monad m => (Char -> m Bool) -> Text -> m (Text, Text)
spanEndM p t0 = go t0
  where
    go Empty = pure (empty, empty)
    go (Chunk t ts) = do
        (t3, t4) <- go ts
        if null t3 then T.spanEndM p t >>= \(t1, t2) -> pure (chunk t1 empty, chunk t2 ts)
        else pure (Chunk t t3, t4)

group :: Text -> [Text]
group =  groupBy (==)

groupBy :: (Char -> Char -> Bool) -> Text -> [Text]
groupBy _  Empty        = []
groupBy eq (Chunk t ts) = cons x ys : groupBy eq zs
                          where (ys,zs) = span (eq x) xs
                                x  = T.head t
                                xs = chunk (T.tail t) ts

inits :: Text -> [Text]
inits t = case initsNE t of
  x :| xs -> x : xs

initsNE :: Text -> NonEmpty Text
initsNE t0 = Empty :| inits' id t0
  where
    inits' _ Empty = []
    inits' f (Chunk t ts) =
      L.map (f . fromStrict) (P.tail (T.inits t)) ++ inits' (f . Chunk t) ts

tails :: Text -> [Text]
tails t = case tailsNE t of
  x :| xs -> x : xs

tailsNE :: Text -> NonEmpty Text
tailsNE ts = case uncons ts of
  Nothing -> Empty :| []
  Just (_, rest) -> ts :| tails rest

splitOn :: Text
        -> Text
        -> [Text]
splitOn pat src
    | null pat        = emptyError "splitOn"
    | isSingleton pat = split (== head pat) src
    | otherwise       = go 0 (indices pat src) src
  where
    go  _ []     cs = [cs]
    go !i (x:xs) cs = let (h, t) = splitAtWord (x-i) cs
                      in  h : go (x+l) xs (dropWords l t)
    l = foldlChunks (\a t -> a + intToInt64 (T.lengthBytes t)) 0 pat

split :: (Char -> Bool) -> Text -> [Text]
split _ Empty = [Empty]
split p (Chunk t0 ts0) = comb [] (T.split p t0) ts0
  where comb acc (s:[]) Empty        = [revChunks (s:acc)]
        comb acc (s:[]) (Chunk t ts) = comb (s:acc) (T.split p t) ts
        comb acc (s:ss) ts           = revChunks (s:acc) : comb [] ss ts
        comb _   []     _            = []
        revChunks = L.foldl' (flip chunk) Empty

chunksOf :: Int64 -> Text -> [Text]
chunksOf k = go
  where
    go t = case splitAt k t of
             (a,b) | null a    -> []
                   | otherwise -> a : go b

lines :: Text -> [Text]
lines Empty = []
lines t = go t
  where
    go Empty = [Empty]
    go (Chunk x xs)
      | endsLine x = L.map fromStrict (T.lines x) ++ lines xs
      | otherwise = lastLine (T.lines x) xs
    -- The last line goes on in the next chunk.
    lastLine [l] xs = case go xs of ~(y : ys) -> chunk l y : ys
    lastLine (l : ls) xs = fromStrict l : lastLine ls xs
    lastLine [] xs = go xs
    endsLine x = T.isSuffixOf (T.singleton '\n') x

words :: Text -> [Text]
words = L.filter (not . null) . split isSpace

unlines :: [Text] -> Text
unlines = concat . L.foldr (\t acc -> t : singleton '\n' : acc) []

unwords :: [Text] -> Text
unwords = intercalate (singleton ' ')

isPrefixOf :: Text -> Text -> Bool
isPrefixOf Empty _  = True
isPrefixOf _ Empty  = False
isPrefixOf (Chunk x xs) (Chunk y ys)
    | lx == ly  = x == y  && isPrefixOf xs ys
    | lx <  ly  = x == yh && isPrefixOf xs (Chunk yt ys)
    | otherwise = xh == y && isPrefixOf (Chunk xt xs) ys
  where (xh,xt) = T.splitAt ly x
        (yh,yt) = T.splitAt lx y
        lx = T.length x
        ly = T.length y

isSuffixOf :: Text -> Text -> Bool
isSuffixOf x y = reverse x `isPrefixOf` reverse y

isInfixOf :: Text -> Text -> Bool
isInfixOf needle haystack
    | null needle        = True
    | isSingleton needle = elem (head needle) haystack
    | otherwise          = not . L.null . indices needle $ haystack

stripPrefix :: Text -> Text -> Maybe Text
stripPrefix p t
    | null p    = Just t
    | otherwise = case commonPrefixes p t of
                    Just (_,c,r) | null c -> Just r
                    _                     -> Nothing

commonPrefixes :: Text -> Text -> Maybe (Text,Text,Text)
commonPrefixes Empty _ = Nothing
commonPrefixes _ Empty = Nothing
commonPrefixes a0 b0   = Just (go a0 b0 [])
  where
    go t0@(Chunk x xs) t1@(Chunk y ys) ps
        = case T.commonPrefixes x y of
            Just (p,a,b)
              | T.null a  -> go xs (chunk b ys) (p:ps)
              | T.null b  -> go (chunk a xs) ys (p:ps)
              | otherwise -> (fromChunks (L.reverse (p:ps)),chunk a xs, chunk b ys)
            Nothing       -> (fromChunks (L.reverse ps),t0,t1)
    go t0 t1 ps = (fromChunks (L.reverse ps),t0,t1)

stripSuffix :: Text -> Text -> Maybe Text
stripSuffix p t = reverse `fmap` stripPrefix (reverse p) (reverse t)

filter :: (Char -> Bool) -> Text -> Text
filter p = foldrChunks (chunk . T.filter p) Empty

find :: (Char -> Bool) -> Text -> Maybe Char
find p t = L.find p (unpack t)

elem :: Char -> Text -> Bool
elem c t = any (== c) t

partition :: (Char -> Bool) -> Text -> (Text, Text)
partition p t = (filter p t, filter (not . p) t)

index :: Text -> Int64 -> Char
index t n
  | n < 0 = fusionError "index" "Negative index"
  | otherwise = maybe (fusionError "index" "Index too large") fst (uncons (drop n t))

count :: Text -> Text -> Int64
count pat
    | null pat        = emptyError "count"
    | otherwise       = go 0  . indices pat
  where go !n []     = n
        go !n (_:xs) = go (n+1) xs

countChar :: Char -> Text -> Int64
countChar c t = foldl' (\n d -> if c == d then n + 1 else n) 0 t

zip :: Text -> Text -> [(Char,Char)]
zip a b = P.zip (unpack a) (unpack b)

zipWith :: (Char -> Char -> Char) -> Text -> Text -> Text
zipWith f t1 t2 = pack (P.zipWith f (unpack t1) (unpack t2))

show :: Show a => a -> Text
show = pack . P.show

isSingleton :: Text -> Bool
isSingleton t = compareLength t 1 == EQ

emptyError :: String -> a
emptyError fun = error ("Data.Text.Lazy." ++ fun ++ ": empty input")

fusionError :: String -> String -> a
fusionError name message =
  error ("Data.Text.Internal.Fusion.Common." ++ name ++ ": " ++ message)

intToInt64 :: Int -> Int64
intToInt64 = fromIntegral

int64ToInt :: Int64 -> Int
int64ToInt = fromIntegral

-- The text before a byte, and the text from it.

splitAtWord :: Int64 -> Text -> (Text, Text)
splitAtWord _ Empty = (empty, empty)
splitAtWord x (Chunk c cs)
  | y >= len = let (h, t) = splitAtWord (x - intToInt64 len) cs in (Chunk c h, t)
  | otherwise = (chunk (T.slice 0 y c) empty, chunk (T.slice y (len - y) c) cs)
  where
    y = int64ToInt x
    len = T.lengthBytes c

-- The bytes where a text that is not empty starts in another. The places do not overlap, and
-- the list needs only the chunks up to the place that it gives.

indices :: Text -> Text -> [Int64]
indices needle = go 0 0
  where
    size = foldlChunks (\n c -> n + T.lengthBytes c) 0 needle
    -- The next place is `skip` bytes or more after the first byte of `t`.
    go _ _ Empty = []
    go base skip t@(Chunk c cs)
      | skip >= len = go (base + intToInt64 len) (skip - len) cs
      | startsAt needle (Chunk (T.slice skip (len - skip) c) cs) =
          (base + intToInt64 skip) : go base (skip + size) t
      | otherwise = go base (skip + 1) t
      where
        len = T.lengthBytes c

-- Whether the bytes of a text start with those of another.

startsAt :: Text -> Text -> Bool
startsAt Empty _ = True
startsAt _ Empty = False
startsAt (Chunk a as) (Chunk b bs) =
  let la = T.lengthBytes a
      lb = T.lengthBytes b
      n = min la lb
  in T.isPrefixOf (T.slice 0 n a) b
       && startsAt (chunk (T.slice n (la - n) a) as) (chunk (T.slice n (lb - n) b) bs)
