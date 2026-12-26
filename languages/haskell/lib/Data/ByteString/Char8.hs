{-# LANGUAGE CPP #-}
-- Strict byte strings as characters from 0 to 255 (ADR 0135, ADR 0198). After
-- Data.ByteString.Char8 of bytestring 0.12.2.0 (see NOTICE).
module Data.ByteString.Char8
  ( ByteString
  , StrictByteString
  , (!?)
  , all
  , any
  , append
  , break
  , breakEnd
  , breakSubstring
  , concat
  , concatMap
  , cons
  , copy
  , count
  , drop
  , dropEnd
  , dropSpace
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
  , fromStrict
  , group
  , groupBy
  , appendFile
  , getContents
  , hGetContents
  , hGetSome
  , hPut
  , hPutStr
  , hPutStrLn
  , interact
  , putStr
  , putStrLn
  , head
  , index
  , indexMaybe
  , init
  , inits
  , initsNE
  , intercalate
  , intersperse
  , isInfixOf
  , isPrefixOf
  , isSuffixOf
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
  , readFile
  , writeFile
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
  , replicate
  , reverse
  , scanl
  , scanl1
  , scanr
  , scanr1
  , singleton
  , snoc
  , sort
  , span
  , spanEnd
  , split
  , splitAt
  , splitWith
  , strip
  , stripPrefix
  , stripSuffix
  , tail
  , tails
  , tailsNE
  , take
  , takeEnd
  , takeWhile
  , takeWhileEnd
  , toStrict
  , transpose
  , uncons
  , unfoldr
  , unfoldrN
  , unlines
  , unpack
  , unsnoc
  , unwords
  , unzip
  , words
  , zip
  , zipWith
#ifdef MIMOID_FFI
  , packCString
  , packCStringLen
  , useAsCString
  , useAsCStringLen
#endif
  ) where

import Prelude hiding
  ( reverse, head, tail, last, init, map, concat, any, take, drop, splitAt, takeWhile
  , dropWhile, span, break, filter, all, concatMap, scanl, scanl1, scanr, scanr1, readFile
  , replicate, zip, zipWith, unzip, notElem, elem, foldl, foldl', foldl1, foldr, foldr1
  , length, null, maximum, minimum, lines, unlines, words, unwords
  , appendFile, getContents, interact, putStr, putStrLn, writeFile
  )
import qualified Prelude as P
import Data.ByteString
  ( ByteString, StrictByteString, append, breakSubstring, concat, copy, drop, dropEnd
  , empty, group, init, inits, initsNE, intercalate, isInfixOf, isPrefixOf, isSuffixOf, length
  , null, reverse, sort, splitAt, stripPrefix, stripSuffix, tail, tails, tailsNE, take, takeEnd
  , transpose, hGetSome, hPut, readFile, fromStrict, toStrict
  , appendFile, getContents, hGetContents, hPutStr, interact, putStr, writeFile
  )
import qualified Data.ByteString as B
#ifdef MIMOID_FFI
import Data.ByteString.CString (packCString, packCStringLen, useAsCString, useAsCStringLen)
#endif
import Data.ByteString.Internal
  ( c2w
  , isSpaceWord8
  , packChars
  , readBounded
  , readDigits
  , unpackChars
  , w2c
  )
import Data.Char (isSpace)
import Data.Int (Int16, Int32, Int64, Int8)
import Data.Word (Word16, Word32, Word64, Word8)
import GHC.Internal.Handle (Handle, stdout)
import Numeric.Natural (Natural)

infixl 9 !?

singleton :: Char -> ByteString
singleton = B.singleton . c2w

pack :: String -> ByteString
pack = packChars

unpack :: ByteString -> [Char]
unpack = unpackChars

infixr 5 `cons`
infixl 5 `snoc`

cons :: Char -> ByteString -> ByteString
cons = B.cons . c2w

snoc :: ByteString -> Char -> ByteString
snoc p = B.snoc p . c2w

uncons :: ByteString -> Maybe (Char, ByteString)
uncons bs = case B.uncons bs of
                  Nothing -> Nothing
                  Just (w, bs') -> Just (w2c w, bs')

unsnoc :: ByteString -> Maybe (ByteString, Char)
unsnoc bs = case B.unsnoc bs of
                  Nothing -> Nothing
                  Just (bs', w) -> Just (bs', w2c w)

head :: ByteString -> Char
head = w2c . B.head

last :: ByteString -> Char
last = w2c . B.last

map :: (Char -> Char) -> ByteString -> ByteString
map f = B.map (c2w . f . w2c)

intersperse :: Char -> ByteString -> ByteString
intersperse = B.intersperse . c2w

foldl :: (a -> Char -> a) -> a -> ByteString -> a
foldl f = B.foldl (\a c -> f a (w2c c))

foldl' :: (a -> Char -> a) -> a -> ByteString -> a
foldl' f = B.foldl' (\a c -> f a (w2c c))

foldr :: (Char -> a -> a) -> a -> ByteString -> a
foldr f = B.foldr (f . w2c)

foldr' :: (Char -> a -> a) -> a -> ByteString -> a
foldr' f = B.foldr' (f . w2c)

foldl1 :: (Char -> Char -> Char) -> ByteString -> Char
foldl1 f ps = w2c (B.foldl1 (\x y -> c2w (f (w2c x) (w2c y))) ps)

foldl1' :: (Char -> Char -> Char) -> ByteString -> Char
foldl1' f ps = w2c (B.foldl1' (\x y -> c2w (f (w2c x) (w2c y))) ps)

foldr1 :: (Char -> Char -> Char) -> ByteString -> Char
foldr1 f ps = w2c (B.foldr1 (\x y -> c2w (f (w2c x) (w2c y))) ps)

foldr1' :: (Char -> Char -> Char) -> ByteString -> Char
foldr1' f ps = w2c (B.foldr1' (\x y -> c2w (f (w2c x) (w2c y))) ps)

concatMap :: (Char -> ByteString) -> ByteString -> ByteString
concatMap f = B.concatMap (f . w2c)

any :: (Char -> Bool) -> ByteString -> Bool
any f = B.any (f . w2c)

all :: (Char -> Bool) -> ByteString -> Bool
all f = B.all (f . w2c)

maximum :: ByteString -> Char
maximum = w2c . B.maximum

minimum :: ByteString -> Char
minimum = w2c . B.minimum

mapAccumL :: (acc -> Char -> (acc, Char)) -> acc -> ByteString -> (acc, ByteString)
mapAccumL f = B.mapAccumL (\acc w -> case f acc (w2c w) of (acc', c) -> (acc', c2w c))

mapAccumR :: (acc -> Char -> (acc, Char)) -> acc -> ByteString -> (acc, ByteString)
mapAccumR f = B.mapAccumR (\acc w -> case f acc (w2c w) of (acc', c) -> (acc', c2w c))

scanl :: (Char -> Char -> Char) -> Char -> ByteString -> ByteString
scanl f z = B.scanl (\a b -> c2w (f (w2c a) (w2c b))) (c2w z)

scanl1 :: (Char -> Char -> Char) -> ByteString -> ByteString
scanl1 f = B.scanl1 (\a b -> c2w (f (w2c a) (w2c b)))

scanr :: (Char -> Char -> Char) -> Char -> ByteString -> ByteString
scanr f z = B.scanr (\a b -> c2w (f (w2c a) (w2c b))) (c2w z)

scanr1 :: (Char -> Char -> Char) -> ByteString -> ByteString
scanr1 f = B.scanr1 (\a b -> c2w (f (w2c a) (w2c b)))

replicate :: Int -> Char -> ByteString
replicate n = B.replicate n . c2w

unfoldr :: (a -> Maybe (Char, a)) -> a -> ByteString
unfoldr f = B.unfoldr (fmap k . f)
    where k (i, j) = (c2w i, j)

unfoldrN :: Int -> (a -> Maybe (Char, a)) -> a -> (ByteString, Maybe a)
unfoldrN n f = B.unfoldrN n ((k `fmap`) . f)
    where k (i,j) = (c2w i, j)

takeWhile :: (Char -> Bool) -> ByteString -> ByteString
takeWhile f = B.takeWhile (f . w2c)

takeWhileEnd :: (Char -> Bool) -> ByteString -> ByteString
takeWhileEnd f = B.takeWhileEnd (f . w2c)

dropWhile :: (Char -> Bool) -> ByteString -> ByteString
dropWhile f = B.dropWhile (f . w2c)

dropWhileEnd :: (Char -> Bool) -> ByteString -> ByteString
dropWhileEnd f = B.dropWhileEnd (f . w2c)

break :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
break f = B.break (f . w2c)

span :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
span f = B.span (f . w2c)

spanEnd :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
spanEnd f = B.spanEnd (f . w2c)

breakEnd :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
breakEnd f = B.breakEnd (f . w2c)

split :: Char -> ByteString -> [ByteString]
split = B.split . c2w

splitWith :: (Char -> Bool) -> ByteString -> [ByteString]
splitWith f = B.splitWith (f . w2c)

groupBy :: (Char -> Char -> Bool) -> ByteString -> [ByteString]
groupBy k = B.groupBy (\a b -> k (w2c a) (w2c b))

index :: ByteString -> Int -> Char
index = (w2c .) . B.index

indexMaybe :: ByteString -> Int -> Maybe Char
indexMaybe = (fmap w2c .) . B.indexMaybe

(!?) :: ByteString -> Int -> Maybe Char
(!?) = indexMaybe

elemIndex :: Char -> ByteString -> Maybe Int
elemIndex = B.elemIndex . c2w

elemIndexEnd :: Char -> ByteString -> Maybe Int
elemIndexEnd = B.elemIndexEnd . c2w

elemIndices :: Char -> ByteString -> [Int]
elemIndices = B.elemIndices . c2w

findIndex :: (Char -> Bool) -> ByteString -> Maybe Int
findIndex f = B.findIndex (f . w2c)

findIndexEnd :: (Char -> Bool) -> ByteString -> Maybe Int
findIndexEnd f = B.findIndexEnd (f . w2c)

findIndices :: (Char -> Bool) -> ByteString -> [Int]
findIndices f = B.findIndices (f . w2c)

count :: Char -> ByteString -> Int
count c = B.count (c2w c)

elem :: Char -> ByteString -> Bool
elem    c = B.elem (c2w c)

notElem :: Char -> ByteString -> Bool
notElem c = B.notElem (c2w c)

filter :: (Char -> Bool) -> ByteString -> ByteString
filter f = B.filter (f . w2c)

partition :: (Char -> Bool) -> ByteString -> (ByteString, ByteString)
partition f = B.partition (f . w2c)

find :: (Char -> Bool) -> ByteString -> Maybe Char
find f ps = w2c `fmap` B.find (f . w2c) ps

zip :: ByteString -> ByteString -> [(Char,Char)]
zip ps qs = case uncons ps of
  Nothing         -> []
  Just (psH, psT) -> case uncons qs of
    Nothing         -> []
    Just (qsH, qsT) -> (psH, qsH) : zip psT qsT

zipWith :: (Char -> Char -> a) -> ByteString -> ByteString -> [a]
zipWith f = B.zipWith ((. w2c) . f . w2c)

packZipWith :: (Char -> Char -> Char) -> ByteString -> ByteString -> ByteString
packZipWith f = B.packZipWith f'
    where
        f' c1 c2 = c2w $ f (w2c c1) (w2c c2)

unzip :: [(Char,Char)] -> (ByteString,ByteString)
unzip ls = (pack (P.map fst ls), pack (P.map snd ls))

dropSpace :: ByteString -> ByteString
dropSpace = dropWhile isSpace

strip :: ByteString -> ByteString
strip = dropWhile isSpace . dropWhileEnd isSpace

lines :: ByteString -> [ByteString]
lines ps
    | null ps = []
    | otherwise = case search ps of
             Nothing -> [ps]
             Just n  -> take n ps : lines (drop (n+1) ps)
    where search = elemIndex '\n'

unlines :: [ByteString] -> ByteString
unlines bs = concat [part | b <- bs, part <- [b, newline]]
  where
    newline = singleton '\n'

words :: ByteString -> [ByteString]
words = P.filter (not . B.null) . B.splitWith isSpaceWord8

unwords :: [ByteString] -> ByteString
unwords = intercalate (singleton ' ')

readInt :: ByteString -> Maybe (Int, ByteString)
readInt = readBounded B.uncons

readInt64 :: ByteString -> Maybe (Int64, ByteString)
readInt64 = readBounded B.uncons

readInt32 :: ByteString -> Maybe (Int32, ByteString)
readInt32 = readBounded B.uncons

readInt16 :: ByteString -> Maybe (Int16, ByteString)
readInt16 = readBounded B.uncons

readInt8 :: ByteString -> Maybe (Int8, ByteString)
readInt8 = readBounded B.uncons

readWord :: ByteString -> Maybe (Word, ByteString)
readWord = readBounded B.uncons

readWord64 :: ByteString -> Maybe (Word64, ByteString)
readWord64 = readBounded B.uncons

readWord32 :: ByteString -> Maybe (Word32, ByteString)
readWord32 = readBounded B.uncons

readWord16 :: ByteString -> Maybe (Word16, ByteString)
readWord16 = readBounded B.uncons

readWord8 :: ByteString -> Maybe (Word8, ByteString)
readWord8 = readBounded B.uncons

readInteger :: ByteString -> Maybe (Integer, ByteString)
readInteger b = case B.uncons b of
  Just (45, rest) -> onFirst negate (readDigits B.uncons rest)
  Just (43, rest) -> readDigits B.uncons rest
  _ -> readDigits B.uncons b
  where
    onFirst f = fmap (\(n, rest) -> (f n, rest))

readNatural :: ByteString -> Maybe (Natural, ByteString)
readNatural b = fmap (\(n, rest) -> (fromInteger n, rest)) (readDigits B.uncons b)

-- A short line is one write.
hPutStrLn :: Handle -> ByteString -> IO ()
hPutStrLn h b
  | length b < 1024 = hPut h (B.snoc b 10)
  | otherwise = hPut h b >> hPut h (B.singleton 10)

putStrLn :: ByteString -> IO ()
putStrLn = hPutStrLn stdout
