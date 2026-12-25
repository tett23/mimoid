{-# LANGUAGE CPP #-}
-- Strict byte strings (ADR 0049, ADR 0140, ADR 0198); see Data.ByteString.Internal. A part of
-- a byte string shares its bytes, and `copy` makes one that does not. The order in which bytes
-- are read and written is that of bytestring 0.12.2.0.
module Data.ByteString
  ( ByteString
  , StrictByteString
  , empty
  , singleton
  , pack
  , unpack
  , fromStrict
  , toStrict
  , cons
  , snoc
  , append
  , head
  , uncons
  , unsnoc
  , last
  , tail
  , init
  , null
  , length
  , map
  , reverse
  , intersperse
  , intercalate
  , transpose
  , foldl
  , foldl'
  , foldl1
  , foldl1'
  , foldr
  , foldr'
  , foldr1
  , foldr1'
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
  , splitAt
  , takeWhile
  , takeWhileEnd
  , dropWhile
  , dropWhileEnd
  , span
  , spanEnd
  , break
  , breakEnd
  , group
  , groupBy
  , inits
  , initsNE
  , tails
  , tailsNE
  , stripPrefix
  , stripSuffix
  , split
  , splitWith
  , isPrefixOf
  , isSuffixOf
  , isInfixOf
  , isValidUtf8
  , breakSubstring
  , elem
  , notElem
  , find
  , filter
  , partition
  , index
  , indexMaybe
  , (!?)
  , elemIndex
  , elemIndices
  , elemIndexEnd
  , findIndex
  , findIndices
  , findIndexEnd
  , count
  , zip
  , zipWith
  , packZipWith
  , unzip
  , sort
  , copy
  , readFile
  , writeFile
  , appendFile
  , getContents
  , hGetContents
  , hGetSome
  , hPut
  , hPutStr
  , putStr
  , interact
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
  , length, null, maximum, minimum, writeFile
  , appendFile, getContents, interact, putStr
  )
import qualified Prelude as P
#ifdef MIMOID_FFI
import Data.ByteString.CString (packCString, packCStringLen, useAsCString, useAsCStringLen)
#endif
import Control.Exception (throwIO)
import Data.ByteString.Internal
import Data.ByteString.Lazy.Internal (fromStrict, toStrict)
import qualified Data.List as List
import Data.Word (Word8)
import GHC.Internal.Handle (Handle, handleNumber, stdin, stdout)
import GHC.Internal.IO (IOMode (..), Prim'Bytes, ensureNotLazy, hGetBytes, hPutBytes, readBytes, withBinaryFile)
import GHC.Internal.IOError (handleError)

prim'bytesNew :: Int -> IO Bytes
prim'bytesLen :: Bytes -> Int
prim'unsafeCoerce :: a -> b
prim'word8ToInt :: Word8 -> Int
prim'hGetSomeInto :: Int -> Bytes -> Int -> IO Int

infixr 5 `cons`
infixl 5 `snoc`
infixl 9 !?

singleton :: Word8 -> ByteString
singleton w = fillSlice 1 (\_ -> w)

pack :: [Word8] -> ByteString
pack = packBytes

unpack :: ByteString -> [Word8]
unpack = unpackBytes

copy :: ByteString -> ByteString
copy b = createSlice (length b) (\d -> copySlice d 0 b)

null :: ByteString -> Bool
null b = length b <= 0

-- The byte at an index that is inside the byte string.
at :: ByteString -> Int -> Word8
at (BytesSlice b o _) i = getByte b (o + i)

cons :: Word8 -> ByteString -> ByteString
cons w b = createSlice (length b + 1) (\d -> setByte d 0 w >> copySlice d 1 b)

snoc :: ByteString -> Word8 -> ByteString
snoc b w =
  let n = length b
  in createSlice (n + 1) (\d -> copySlice d 0 b >> setByte d n w)

append :: ByteString -> ByteString -> ByteString
append = (<>)

head :: ByteString -> Word8
head b = if null b then emptyError "head" else at b 0

last :: ByteString -> Word8
last b = if null b then emptyError "last" else at b (length b - 1)

tail :: ByteString -> ByteString
tail b = if null b then emptyError "tail" else slice 1 (length b - 1) b

init :: ByteString -> ByteString
init b = if null b then emptyError "init" else slice 0 (length b - 1) b

uncons :: ByteString -> Maybe (Word8, ByteString)
uncons b = if null b then Nothing else Just (at b 0, slice 1 (length b - 1) b)

unsnoc :: ByteString -> Maybe (ByteString, Word8)
unsnoc b =
  let n = length b - 1
  in if n < 0 then Nothing else Just (slice 0 n b, at b n)

map :: (Word8 -> Word8) -> ByteString -> ByteString
map f b = fillSlice (length b) (\i -> f (at b i))

reverse :: ByteString -> ByteString
reverse b =
  let n = length b
  in fillSlice n (\i -> at b (n - 1 - i))

intersperse :: Word8 -> ByteString -> ByteString
intersperse w b
  | length b < 2 = b
  | otherwise = fillSlice (2 * length b - 1) (\i -> if odd i then w else at b (i `quot` 2))

transpose :: [ByteString] -> [ByteString]
transpose = P.map pack . List.transpose . P.map unpack

intercalate :: ByteString -> [ByteString] -> ByteString
intercalate _ [] = empty
intercalate _ [b] = b
intercalate sep (b0 : bs) =
  let n = length sep
      add acc b = checkedAdd "intercalate" (checkedAdd "intercalate" acc n) (length b)
      go _ _ [] = return ()
      go d i (b : more) = copySlice d i sep >> copySlice d (i + n) b >> go d (i + n + length b) more
  in createSlice (P.foldl' add (length b0) bs) (\d -> copySlice d 0 b0 >> go d (length b0) bs)

foldl :: (a -> Word8 -> a) -> a -> ByteString -> a
foldl f z b = go (length b - 1)
  where
    go i = if i < 0 then z else f (go (i - 1)) (at b i)

foldl' :: (a -> Word8 -> a) -> a -> ByteString -> a
foldl' f z (BytesSlice b o n) = z `seq` go o z
  where
    end = o + n
    go i acc = if i >= end then acc else let acc' = f acc (getByte b i) in acc' `seq` go (i + 1) acc'

foldr :: (Word8 -> a -> a) -> a -> ByteString -> a
foldr f z (BytesSlice b o n) = go o
  where
    end = o + n
    go i = if i >= end then z else f (getByte b i) (go (i + 1))

foldr' :: (Word8 -> a -> a) -> a -> ByteString -> a
foldr' f z b = z `seq` go (length b - 1) z
  where
    go i acc = if i < 0 then acc else let acc' = f (at b i) acc in acc' `seq` go (i - 1) acc'

foldl1 :: (Word8 -> Word8 -> Word8) -> ByteString -> Word8
foldl1 f b = maybe (emptyError "foldl1") (\(w, rest) -> foldl f w rest) (uncons b)

foldl1' :: (Word8 -> Word8 -> Word8) -> ByteString -> Word8
foldl1' f b = maybe (emptyError "foldl1'") (\(w, rest) -> foldl' f w rest) (uncons b)

foldr1 :: (Word8 -> Word8 -> Word8) -> ByteString -> Word8
foldr1 f b = maybe (emptyError "foldr1") (\(rest, w) -> foldr f w rest) (unsnoc b)

foldr1' :: (Word8 -> Word8 -> Word8) -> ByteString -> Word8
foldr1' f b = maybe (emptyError "foldr1'") (\(rest, w) -> foldr' f w rest) (unsnoc b)

concat :: [ByteString] -> ByteString
concat = mconcat

concatMap :: (Word8 -> ByteString) -> ByteString -> ByteString
concatMap f b = concat (P.map f (unpack b))

any :: (Word8 -> Bool) -> ByteString -> Bool
any p b = findIndexOrLength p b < length b

all :: (Word8 -> Bool) -> ByteString -> Bool
all p b = findIndexOrLength (not . p) b >= length b

maximum :: ByteString -> Word8
maximum b = if null b then emptyError "maximum" else foldl1' max b

minimum :: ByteString -> Word8
minimum b = if null b then emptyError "minimum" else foldl1' min b

mapAccumL :: (acc -> Word8 -> (acc, Word8)) -> acc -> ByteString -> (acc, ByteString)
mapAccumL f acc0 b = swap (createTrimmed n (go 0 acc0))
  where
    n = length b
    go i acc d = acc `seq`
      if i >= n
        then return (n, acc)
        else case f acc (at b i) of (acc', w) -> setByte d i w >> go (i + 1) acc' d

mapAccumR :: (acc -> Word8 -> (acc, Word8)) -> acc -> ByteString -> (acc, ByteString)
mapAccumR f acc0 b = swap (createTrimmed n (go (n - 1) acc0))
  where
    n = length b
    go i acc d
      | i < 0 = return (n, acc)
      | otherwise = acc `seq` case f acc (at b i) of (acc', w) -> setByte d i w >> go (i - 1) acc' d

swap :: (a, b) -> (b, a)
swap (x, y) = (y, x)

scanl :: (Word8 -> Word8 -> Word8) -> Word8 -> ByteString -> ByteString
scanl f z b = createSlice (length b + 1) (go 0 z)
  where
    go i acc d =
      setByte d i acc >> if i >= length b then return () else go (i + 1) (f acc (at b i)) d

scanl1 :: (Word8 -> Word8 -> Word8) -> ByteString -> ByteString
scanl1 f b = maybe empty (\(w, rest) -> scanl f w rest) (uncons b)

scanr :: (Word8 -> Word8 -> Word8) -> Word8 -> ByteString -> ByteString
scanr f z b = createSlice (length b + 1) (go (length b) z)
  where
    go i acc d = setByte d i acc >> if i <= 0 then return () else go (i - 1) (f (at b (i - 1)) acc) d

scanr1 :: (Word8 -> Word8 -> Word8) -> ByteString -> ByteString
scanr1 f b = maybe empty (\(rest, w) -> scanr f w rest) (unsnoc b)

replicate :: Int -> Word8 -> ByteString
replicate n w = if n <= 0 then empty else fillSlice n (\_ -> w)

unfoldr :: (a -> Maybe (Word8, a)) -> a -> ByteString
unfoldr f = concat . go 32 64
  where
    go n n' x = case unfoldrN n f x of
      (b, Nothing) -> [b]
      (b, Just x') -> b : go n' (n + n') x'

unfoldrN :: Int -> (a -> Maybe (Word8, a)) -> a -> (ByteString, Maybe a)
unfoldrN n f x0
  | n < 0 = (empty, Just x0)
  | otherwise = createTrimmed n (go 0 x0)
  where
    go i x d
      | i == n = return (i, Just x)
      | otherwise = case f x of
          Nothing -> return (i, Nothing)
          Just (w, x') -> setByte d i w >> go (i + 1) x' d

take :: Int -> ByteString -> ByteString
take n b
  | n <= 0 = empty
  | n >= length b = b
  | otherwise = slice 0 n b

takeEnd :: Int -> ByteString -> ByteString
takeEnd n b = drop (length b - max 0 n) b

drop :: Int -> ByteString -> ByteString
drop n b
  | n <= 0 = b
  | n >= length b = empty
  | otherwise = slice n (length b - n) b

dropEnd :: Int -> ByteString -> ByteString
dropEnd n b = take (length b - max 0 n) b

splitAt :: Int -> ByteString -> (ByteString, ByteString)
splitAt n b = (take n b, drop n b)

takeWhile :: (Word8 -> Bool) -> ByteString -> ByteString
takeWhile p b = take (findIndexOrLength (not . p) b) b

dropWhile :: (Word8 -> Bool) -> ByteString -> ByteString
dropWhile p b = drop (findIndexOrLength (not . p) b) b

takeWhileEnd :: (Word8 -> Bool) -> ByteString -> ByteString
takeWhileEnd p b = drop (afterLast (not . p) b) b

dropWhileEnd :: (Word8 -> Bool) -> ByteString -> ByteString
dropWhileEnd p b = take (afterLast (not . p) b) b

-- The number of bytes up to the last one that satisfies the predicate.
afterLast :: (Word8 -> Bool) -> ByteString -> Int
afterLast p b = go (length b)
  where
    go n = if n <= 0 || p (at b (n - 1)) then n else go (n - 1)

break :: (Word8 -> Bool) -> ByteString -> (ByteString, ByteString)
break p b = splitAt (findIndexOrLength p b) b

breakEnd :: (Word8 -> Bool) -> ByteString -> (ByteString, ByteString)
breakEnd p b = splitAt (afterLast p b) b

span :: (Word8 -> Bool) -> ByteString -> (ByteString, ByteString)
span p = break (not . p)

spanEnd :: (Word8 -> Bool) -> ByteString -> (ByteString, ByteString)
spanEnd p = breakEnd (not . p)

splitWith :: (Word8 -> Bool) -> ByteString -> [ByteString]
splitWith p b0 = if null b0 then [] else go b0
  where
    go b =
      let n = findIndexOrLength p b
      in if n >= length b then [b] else slice 0 n b : go (slice (n + 1) (length b - n - 1) b)

split :: Word8 -> ByteString -> [ByteString]
split w = splitWith (== w)

group :: ByteString -> [ByteString]
group = groupBy (==)

groupBy :: (Word8 -> Word8 -> Bool) -> ByteString -> [ByteString]
groupBy k b = case uncons b of
  Nothing -> []
  Just (w, rest) ->
    let n = 1 + findIndexOrLength (not . k w) rest
    in take n b : groupBy k (drop n b)

inits :: ByteString -> [ByteString]
inits b = case initsNE b of
  x :| xs -> x : xs

initsNE :: ByteString -> NonEmpty ByteString
initsNE b = b `seq` (empty :| [take n b | n <- [1 .. length b]])

tails :: ByteString -> [ByteString]
tails b = case tailsNE b of
  x :| xs -> x : xs

tailsNE :: ByteString -> NonEmpty ByteString
tailsNE b
  | null b = empty :| []
  | otherwise = b :| tails (drop 1 b)

index :: ByteString -> Int -> Word8
index b n
  | n < 0 = moduleError "index" ("negative index: " ++ show n)
  | n >= length b =
      moduleError "index" ("index too large: " ++ show n ++ ", length = " ++ show (length b))
  | otherwise = at b n

indexMaybe, (!?) :: ByteString -> Int -> Maybe Word8
indexMaybe b n = if n < 0 || n >= length b then Nothing else Just $! at b n
(!?) = indexMaybe

elemIndex :: Word8 -> ByteString -> Maybe Int
elemIndex w = findIndex (== w)

elemIndexEnd :: Word8 -> ByteString -> Maybe Int
elemIndexEnd w = findIndexEnd (== w)

elemIndices :: Word8 -> ByteString -> [Int]
elemIndices w = findIndices (== w)

count :: Word8 -> ByteString -> Int
count w = foldl' (\n x -> if x == w then n + 1 else n) 0

findIndex :: (Word8 -> Bool) -> ByteString -> Maybe Int
findIndex p b =
  let n = findIndexOrLength p b
  in if n >= length b then Nothing else Just n

findIndexEnd :: (Word8 -> Bool) -> ByteString -> Maybe Int
findIndexEnd p b =
  let n = afterLast p b
  in if n <= 0 then Nothing else Just (n - 1)

findIndices :: (Word8 -> Bool) -> ByteString -> [Int]
findIndices p b = go 0
  where
    go i
      | i >= length b = []
      | p (at b i) = i : go (i + 1)
      | otherwise = go (i + 1)

elem :: Word8 -> ByteString -> Bool
elem w = any (== w)

notElem :: Word8 -> ByteString -> Bool
notElem w = all (/= w)

find :: (Word8 -> Bool) -> ByteString -> Maybe Word8
find p b = P.fmap (at b) (findIndex p b)

filter :: (Word8 -> Bool) -> ByteString -> ByteString
filter p b = if null b then b else fst (createTrimmed n (go 0 0))
  where
    n = length b
    go i k d
      | i >= n = return (k, ())
      | otherwise =
          let w = at b i
          in if p w then setByte d k w >> go (i + 1) (k + 1) d else go (i + 1) k d

partition :: (Word8 -> Bool) -> ByteString -> (ByteString, ByteString)
partition p b = (filter p b, filter (not . p) b)

isPrefixOf :: ByteString -> ByteString -> Bool
isPrefixOf (BytesSlice p po n) (BytesSlice b bo m) = n <= m && sameBytes p po b bo n

isSuffixOf :: ByteString -> ByteString -> Bool
isSuffixOf (BytesSlice p po n) (BytesSlice b bo m) = n <= m && sameBytes p po b (bo + m - n) n

isInfixOf :: ByteString -> ByteString -> Bool
isInfixOf p b = null p || not (null (snd (breakSubstring p b)))

stripPrefix :: ByteString -> ByteString -> Maybe ByteString
stripPrefix p b =
  let n = length p
  in if isPrefixOf p b then Just (slice n (length b - n) b) else Nothing

stripSuffix :: ByteString -> ByteString -> Maybe ByteString
stripSuffix p b = if isSuffixOf p b then Just (slice 0 (length b - length p) b) else Nothing

breakSubstring :: ByteString -> ByteString -> (ByteString, ByteString)
breakSubstring needle@(BytesSlice nb no n) b@(BytesSlice hb ho m)
  | n == 0 = (empty, b)
  | otherwise = go 0
  where
    go i
      | i + n > m = (b, empty)
      | sameBytes nb no hb (ho + i) n = (slice 0 i b, slice i (m - i) b)
      | otherwise = go (i + 1)

-- A lead byte allows a range for the byte after it, and the others are from 0x80 to 0xBF.
isValidUtf8 :: ByteString -> Bool
isValidUtf8 b = go 0
  where
    n = length b
    byte i = prim'word8ToInt (at b i)
    within low high i = i < n && byte i >= low && byte i <= high
    go i
      | i >= n = True
      | w < 0x80 = go (i + 1)
      | w < 0xC2 = False
      | w < 0xE0 = within 0x80 0xBF (i + 1) && go (i + 2)
      | w < 0xF0 =
          within (if w == 0xE0 then 0xA0 else 0x80) (if w == 0xED then 0x9F else 0xBF) (i + 1)
            && within 0x80 0xBF (i + 2)
            && go (i + 3)
      | w < 0xF5 =
          within (if w == 0xF0 then 0x90 else 0x80) (if w == 0xF4 then 0x8F else 0xBF) (i + 1)
            && within 0x80 0xBF (i + 2)
            && within 0x80 0xBF (i + 3)
            && go (i + 4)
      | otherwise = False
      where
        w = byte i

zip :: ByteString -> ByteString -> [(Word8, Word8)]
zip = zipWith (,)

zipWith :: (Word8 -> Word8 -> a) -> ByteString -> ByteString -> [a]
zipWith f a b = go 0
  where
    n = min (length a) (length b)
    go i = if i >= n then [] else f (at a i) (at b i) : go (i + 1)

packZipWith :: (Word8 -> Word8 -> Word8) -> ByteString -> ByteString -> ByteString
packZipWith f a b = fillSlice (min (length a) (length b)) (\i -> f (at a i) (at b i))

unzip :: [(Word8, Word8)] -> (ByteString, ByteString)
unzip ps = (pack (P.map fst ps), pack (P.map snd ps))

sort :: ByteString -> ByteString
sort b = pack (List.sort (unpack b))

emptyError :: String -> a
emptyError name = moduleError name "empty ByteString"

moduleError :: String -> String -> a
moduleError name message = error ("Data.ByteString." ++ name ++ ": " ++ message)

-- The first `got` of the `n` bytes that a read could have filled.
filled :: Bytes -> Int -> Int -> ByteString
filled buf n got = if got < n then copy (BytesSlice buf 0 got) else BytesSlice buf 0 n

readFile :: FilePath -> IO ByteString
readFile path = fmap whole (readBytes "readFile" path)

-- All the bytes that `GHC.Internal.IO` gives.
whole :: Prim'Bytes -> ByteString
whole b = let d = prim'unsafeCoerce b in BytesSlice d 0 (prim'bytesLen d)

writeFile :: FilePath -> ByteString -> IO ()
writeFile path bs = withBinaryFile path WriteMode (\h -> hPut h bs)

appendFile :: FilePath -> ByteString -> IO ()
appendFile path bs = withBinaryFile path AppendMode (\h -> hPut h bs)

-- The rest of the input. The handle is closed.
hGetContents :: Handle -> IO ByteString
hGetContents h = fmap whole (hGetBytes "hGetContents" h)

getContents :: IO ByteString
getContents = hGetContents stdin

hGetSome :: Handle -> Int -> IO ByteString
hGetSome h n =
  if n <= 0
    then return empty
    else do
      ensureNotLazy "hGetSome" h
      buf <- prim'bytesNew n
      got <- prim'hGetSomeInto (handleNumber h) buf n
      if got < 0
        then throwIO (handleError "hGetSome" h got)
        else if got == 0
          then return empty
          else return $! filled buf n got

hPut :: Handle -> ByteString -> IO ()
hPut h bs@(BytesSlice b o len)
  | len == 0 = return ()
  | o /= 0 = hPut h (copy bs)
  | otherwise = hPutBytes "hPut" h (prim'unsafeCoerce b) len

hPutStr :: Handle -> ByteString -> IO ()
hPutStr = hPut

putStr :: ByteString -> IO ()
putStr = hPut stdout

interact :: (ByteString -> ByteString) -> IO ()
interact f = getContents >>= putStr . f
