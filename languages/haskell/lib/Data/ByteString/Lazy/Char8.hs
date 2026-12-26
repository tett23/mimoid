-- Lazy byte strings as characters from 0 to 255 (ADR 0198). After Data.ByteString.Lazy.Char8
-- of bytestring 0.12.2.0 (see NOTICE).
module Data.ByteString.Lazy.Char8
  ( ByteString
  , LazyByteString
  , (!?)
  , all
  , any
  , append
  , break
  , breakEnd
  , compareLength
  , concat
  , concatMap
  , cons
  , cons'
  , copy
  , count
  , cycle
  , drop
  , dropEnd
  , dropWhile
  , dropWhileEnd
  , elem
  , elemIndex
  , elemIndexEnd
  , elemIndices
  , empty
  , filter
  , find
  , findIndex
  , findIndexEnd
  , findIndices
  , foldl
  , foldl'
  , foldl1
  , foldl1'
  , foldr
  , foldr'
  , foldr1
  , foldr1'
  , fromChunks
  , fromStrict
  , group
  , groupBy
  , hPut
  , head
  , index
  , indexMaybe
  , init
  , inits
  , initsNE
  , intercalate
  , intersperse
  , isPrefixOf
  , isSuffixOf
  , iterate
  , last
  , length
  , lines
  , map
  , mapAccumL
  , mapAccumR
  , maximum
  , minimum
  , notElem
  , null
  , pack
  , packZipWith
  , partition
  , readInt
  , readInt16
  , readInt32
  , readInt64
  , readInt8
  , readInteger
  , readNatural
  , readWord
  , readWord16
  , readWord32
  , readWord64
  , readWord8
  , repeat
  , replicate
  , reverse
  , scanl
  , scanl1
  , scanr
  , scanr1
  , singleton
  , snoc
  , span
  , spanEnd
  , split
  , splitAt
  , splitWith
  , stripPrefix
  , stripSuffix
  , tail
  , tails
  , tailsNE
  , take
  , takeEnd
  , takeWhile
  , takeWhileEnd
  , toChunks
  , toStrict
  , transpose
  , uncons
  , unfoldr
  , unlines
  , unpack
  , unsnoc
  , unwords
  , unzip
  , words
  , zip
  , zipWith
  , appendFile
  , getContents
  , hGetContents
  , hPutStr
  , hPutStrLn
  , interact
  , putStr
  , putStrLn
  , readFile
  , writeFile
  ) where

import Prelude hiding
  ( reverse, head, tail, last, init, map, concat, any, take, drop, splitAt, takeWhile
  , dropWhile, span, break, filter, all, concatMap, scanl, scanl1, scanr, scanr1
  , replicate, zip, zipWith, unzip, notElem, elem, foldl, foldl', foldl1, foldr, foldr1
  , length, null, maximum, minimum, repeat, cycle, iterate, lines, unlines, words, unwords
  , appendFile, getContents, interact, putStr, putStrLn, readFile, writeFile
  )
import qualified Data.ByteString as B
import Data.ByteString.Internal (c2w, isSpaceWord8, readBounded, readDigits, w2c)
import Data.ByteString.Lazy
  ( append, compareLength, concat, copy, cycle, drop, dropEnd, empty, fromChunks, group
  , hPut, init, inits, initsNE, intercalate, isPrefixOf, isSuffixOf, length, null, reverse, splitAt
  , stripPrefix, stripSuffix, tail, tails, tailsNE, take, takeEnd, toChunks, transpose
  , appendFile, getContents, hGetContents, hPutStr, interact, putStr, readFile, writeFile
  )
import qualified Data.ByteString.Lazy as L
import Data.ByteString.Lazy.Internal
import qualified Data.ByteString.Unsafe as B
import Data.Int (Int16, Int32, Int64, Int8)
import qualified Data.List as List
import Data.Word (Word16, Word32, Word64, Word8)
import GHC.Internal.Handle (Handle, stdout)
import Numeric.Natural (Natural)

infixl 9 !?

singleton :: Char -> ByteString
singleton = L.singleton . c2w

pack :: [Char] -> ByteString
pack = packChars

unpack :: ByteString -> [Char]
unpack = unpackChars

infixr 5 `cons`, `cons'`
infixl 5 `snoc`

cons :: Char -> ByteString -> ByteString
cons = L.cons . c2w

cons' :: Char -> ByteString -> ByteString
cons' = L.cons' . c2w

snoc :: ByteString -> Char -> ByteString
snoc p = L.snoc p . c2w

head :: ByteString -> Char
head = w2c . L.head

uncons :: ByteString -> Maybe (Char, ByteString)
uncons bs = case L.uncons bs of
                  Nothing -> Nothing
                  Just (w, bs') -> Just (w2c w, bs')

unsnoc :: ByteString -> Maybe (ByteString, Char)
unsnoc bs = case L.unsnoc bs of
                  Nothing -> Nothing
                  Just (bs', w) -> Just (bs', w2c w)

last :: ByteString -> Char
last = w2c . L.last

map :: (Char -> Char) -> ByteString -> ByteString
map f = L.map (c2w . f . w2c)

intersperse :: Char -> ByteString -> ByteString
intersperse = L.intersperse . c2w

foldl :: (a -> Char -> a) -> a -> ByteString -> a
foldl f = L.foldl (\a c -> f a (w2c c))

foldl' :: (a -> Char -> a) -> a -> ByteString -> a
foldl' f = L.foldl' (\a c -> f a (w2c c))

foldr :: (Char -> a -> a) -> a -> ByteString -> a
foldr f = L.foldr (f . w2c)

foldr' :: (Char -> a -> a) -> a -> ByteString -> a
foldr' f = L.foldr' (f . w2c)

foldl1 :: (Char -> Char -> Char) -> ByteString -> Char
foldl1 f ps = w2c (L.foldl1 (\x y -> c2w (f (w2c x) (w2c y))) ps)

foldl1' :: (Char -> Char -> Char) -> ByteString -> Char
foldl1' f ps = w2c (L.foldl1' (\x y -> c2w (f (w2c x) (w2c y))) ps)

foldr1 :: (Char -> Char -> Char) -> ByteString -> Char
foldr1 f ps = w2c (L.foldr1 (\x y -> c2w (f (w2c x) (w2c y))) ps)

foldr1' :: (Char -> Char -> Char) -> ByteString -> Char
foldr1' f ps = w2c (L.foldr1' (\x y -> c2w (f (w2c x) (w2c y))) ps)

concatMap :: (Char -> ByteString) -> ByteString -> ByteString
concatMap f = L.concatMap (f . w2c)

any :: (Char -> Bool) -> ByteString -> Bool
any f = L.any (f . w2c)

all :: (Char -> Bool) -> ByteString -> Bool
all f = L.all (f . w2c)

maximum :: ByteString -> Char
maximum = w2c . L.maximum

minimum :: ByteString -> Char
minimum = w2c . L.minimum

scanl :: (Char -> Char -> Char) -> Char -> ByteString -> ByteString
scanl f z = L.scanl (\a b -> c2w (f (w2c a) (w2c b))) (c2w z)

scanl1 :: (Char -> Char -> Char) -> ByteString -> ByteString
scanl1 f = L.scanl1 f'
  where f' accumulator value = c2w (f (w2c accumulator) (w2c value))

scanr
    :: (Char -> Char -> Char)
    -> Char
    -> ByteString
    -> ByteString
scanr f = L.scanr f' . c2w
  where f' accumulator value = c2w (f (w2c accumulator) (w2c value))

scanr1 :: (Char -> Char -> Char) -> ByteString -> ByteString
scanr1 f = L.scanr1 f'
  where f' accumulator value = c2w (f (w2c accumulator) (w2c value))

mapAccumL :: (acc -> Char -> (acc, Char)) -> acc -> ByteString -> (acc, ByteString)
mapAccumL f = L.mapAccumL (\a w -> case f a (w2c w) of (a',c) -> (a', c2w c))

mapAccumR :: (acc -> Char -> (acc, Char)) -> acc -> ByteString -> (acc, ByteString)
mapAccumR f = L.mapAccumR (\acc w -> case f acc (w2c w) of (acc', c) -> (acc', c2w c))

iterate :: (Char -> Char) -> Char -> ByteString
iterate f = L.iterate (c2w . f . w2c) . c2w

repeat :: Char -> ByteString
repeat = L.repeat . c2w

replicate :: Int64 -> Char -> ByteString
replicate w c = L.replicate w (c2w c)

unfoldr :: (a -> Maybe (Char, a)) -> a -> ByteString
unfoldr f = L.unfoldr $ \a -> case f a of
                                    Nothing      -> Nothing
                                    Just (c, a') -> Just (c2w c, a')

takeWhile :: (Char -> Bool) -> ByteString -> ByteString
takeWhile f = L.takeWhile (f . w2c)

takeWhileEnd :: (Char -> Bool) -> ByteString -> ByteString
takeWhileEnd f = L.takeWhileEnd (f . w2c)

dropWhile :: (Char -> Bool) -> ByteString -> ByteString
dropWhile f = L.dropWhile (f . w2c)

dropWhileEnd :: (Char -> Bool) -> ByteString -> ByteString
dropWhileEnd f = L.dropWhileEnd (f . w2c)

break :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
break f = L.break (f . w2c)

breakEnd :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
breakEnd f = L.breakEnd (f . w2c)

span :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
span f = L.span (f . w2c)

spanEnd :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
spanEnd f = L.spanEnd (f . w2c)

split :: Char -> ByteString -> [ByteString]
split = L.split . c2w

splitWith :: (Char -> Bool) -> ByteString -> [ByteString]
splitWith f = L.splitWith (f . w2c)

groupBy :: (Char -> Char -> Bool) -> ByteString -> [ByteString]
groupBy k = L.groupBy (\a b -> k (w2c a) (w2c b))

index :: ByteString -> Int64 -> Char
index = (w2c .) . L.index

indexMaybe :: ByteString -> Int64 -> Maybe Char
indexMaybe = (fmap w2c .) . L.indexMaybe

(!?) :: ByteString -> Int64 -> Maybe Char
(!?) = indexMaybe

elemIndex :: Char -> ByteString -> Maybe Int64
elemIndex = L.elemIndex . c2w

elemIndexEnd :: Char -> ByteString -> Maybe Int64
elemIndexEnd = L.elemIndexEnd . c2w

elemIndices :: Char -> ByteString -> [Int64]
elemIndices = L.elemIndices . c2w

findIndex :: (Char -> Bool) -> ByteString -> Maybe Int64
findIndex f = L.findIndex (f . w2c)

findIndexEnd :: (Char -> Bool) -> ByteString -> Maybe Int64
findIndexEnd f = L.findIndexEnd (f . w2c)

findIndices :: (Char -> Bool) -> ByteString -> [Int64]
findIndices f = L.findIndices (f . w2c)

count :: Char -> ByteString -> Int64
count c = L.count (c2w c)

elem :: Char -> ByteString -> Bool
elem c = L.elem (c2w c)

notElem :: Char -> ByteString -> Bool
notElem c = L.notElem (c2w c)

filter :: (Char -> Bool) -> ByteString -> ByteString
filter f = L.filter (f . w2c)

partition :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
partition f = L.partition (f . w2c)

find :: (Char -> Bool) -> ByteString -> Maybe Char
find f ps = w2c `fmap` L.find (f . w2c) ps

zip :: ByteString -> ByteString -> [(Char,Char)]
zip ps qs
    | L.null ps || L.null qs = []
    | otherwise = (head ps, head qs) : zip (L.tail ps) (L.tail qs)

zipWith :: (Char -> Char -> a) -> ByteString -> ByteString -> [a]
zipWith f = L.zipWith ((. w2c) . f . w2c)

packZipWith :: (Char -> Char -> Char) -> ByteString -> ByteString -> ByteString
packZipWith f = L.packZipWith f'
    where
        f' c1 c2 = c2w $ f (w2c c1) (w2c c2)

unzip :: [(Char, Char)] -> (ByteString, ByteString)
unzip ls = (pack (fmap fst ls), pack (fmap snd ls))

lines :: ByteString -> [ByteString]
lines Empty          = []
lines (Chunk c cs) = case B.elemIndex (c2w '\n') c of
  Just n -> chunk (B.unsafeTake n c) Empty : lines (chunk (B.unsafeDrop (n + 1) c) cs)
  -- The line goes on in the next chunk, which is not asked for yet.
  Nothing ->
    let (l, ls) = case lines cs of
          [] -> (Empty, [])
          x : xs -> (x, xs)
    in Chunk c l : ls

unlines :: [ByteString] -> ByteString
unlines = List.foldr (\x t -> x `append` cons '\n' t) Empty

words :: ByteString -> [ByteString]
words = List.filter (not . L.null) . L.splitWith isSpaceWord8

unwords :: [ByteString] -> ByteString
unwords = intercalate (singleton ' ')

readInt :: ByteString -> Maybe (Int, ByteString)
readInt = readBounded L.uncons

readInt64 :: ByteString -> Maybe (Int64, ByteString)
readInt64 = readBounded L.uncons

readInt32 :: ByteString -> Maybe (Int32, ByteString)
readInt32 = readBounded L.uncons

readInt16 :: ByteString -> Maybe (Int16, ByteString)
readInt16 = readBounded L.uncons

readInt8 :: ByteString -> Maybe (Int8, ByteString)
readInt8 = readBounded L.uncons

readWord :: ByteString -> Maybe (Word, ByteString)
readWord = readBounded L.uncons

readWord64 :: ByteString -> Maybe (Word64, ByteString)
readWord64 = readBounded L.uncons

readWord32 :: ByteString -> Maybe (Word32, ByteString)
readWord32 = readBounded L.uncons

readWord16 :: ByteString -> Maybe (Word16, ByteString)
readWord16 = readBounded L.uncons

readWord8 :: ByteString -> Maybe (Word8, ByteString)
readWord8 = readBounded L.uncons

readInteger :: ByteString -> Maybe (Integer, ByteString)
readInteger b = case L.uncons b of
  Just (45, rest) -> onFirst negate (readDigits L.uncons rest)
  Just (43, rest) -> readDigits L.uncons rest
  _ -> readDigits L.uncons b
  where
    onFirst f = fmap (\(n, rest) -> (f n, rest))

readNatural :: ByteString -> Maybe (Natural, ByteString)
readNatural b = fmap (\(n, rest) -> (fromInteger n, rest)) (readDigits L.uncons b)

hPutStrLn :: Handle -> ByteString -> IO ()
hPutStrLn h b = hPut h b >> hPut h (L.singleton 10)

putStrLn :: ByteString -> IO ()
putStrLn = hPutStrLn stdout
