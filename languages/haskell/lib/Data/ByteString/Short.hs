{-# LANGUAGE CPP #-}
{-# LANGUAGE MagicHash #-}
{-# LANGUAGE PatternSynonyms #-}
{-# LANGUAGE TypeFamilies #-}
{-# LANGUAGE NoMonoLocalBinds #-}
-- Short byte strings (ADR 0198): a byte array of its own, which no other byte string shares.
-- The functions are those of Data.ByteString.
module Data.ByteString.Short
  ( ShortByteString (..)
  , pattern SBS
  , (!?)
  , all
  , any
  , append
  , break
  , breakEnd
  , breakSubstring
  , concat
  , cons
  , count
  , drop
  , dropEnd
  , dropWhile
  , dropWhileEnd
  , elem
  , elemIndex
  , elemIndices
  , empty
  , filter
  , find
  , findIndex
  , findIndices
  , foldl
  , foldl'
  , foldl1
  , foldl1'
  , foldr
  , foldr'
  , foldr1
  , foldr1'
  , fromShort
  , head
  , index
  , indexMaybe
  , init
  , intercalate
  , isInfixOf
  , isPrefixOf
  , isSuffixOf
  , isValidUtf8
  , last
  , length
  , map
  , null
  , pack
  , partition
  , replicate
  , reverse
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
  , take
  , takeEnd
  , takeWhile
  , takeWhileEnd
  , toShort
  , uncons
  , unfoldr
  , unfoldrN
  , unpack
  , unsnoc
#ifdef MIMOID_FFI
  , packCString
  , packCStringLen
  , useAsCString
  , useAsCStringLen
#endif
  ) where

import Prelude hiding
  ( reverse, head, tail, last, init, map, concat, any, take, drop, splitAt, takeWhile
  , dropWhile, span, break, filter, all, replicate, notElem, elem, foldl, foldl', foldl1
  , foldr, foldr1, length, null
  )
import qualified Prelude as P
import Data.Array.Byte (ByteArray (..))
import qualified Data.ByteString as B
import qualified Data.ByteString.Internal as BI
import Data.String (IsString (..))
import Data.Word (Word8)
import GHC.Exts (ByteArray#, unsafeCoerce#)
import GHC.IsList (IsList (..))
#ifdef MIMOID_FFI
import Foreign.C.String (CString, CStringLen)
#endif

newtype ShortByteString = ShortByteString {unShortByteString :: ByteArray}

pattern SBS :: ByteArray# -> ShortByteString
pattern SBS b = ShortByteString (ByteArray b)

infixl 9 !?
infixr 5 `cons`
infixl 5 `snoc`

instance Eq ShortByteString where
  a == b = fromShort a == fromShort b

instance Ord ShortByteString where
  compare a b = compare (fromShort a) (fromShort b)

instance Show ShortByteString where
  showsPrec d b = showsPrec d (fromShort b)

instance Read ShortByteString where
  readsPrec d s = [(toShort b, rest) | (b, rest) <- readsPrec d s]

instance Semigroup ShortByteString where
  (<>) = append
  stimes n b = toShort (stimes n (fromShort b))

instance Monoid ShortByteString where
  mempty = empty
  mconcat = concat

instance IsString ShortByteString where
  fromString s = toShort (fromString s)

instance IsList ShortByteString where
  type Item ShortByteString = Word8
  fromList = pack
  toList = unpack

toShort :: B.ByteString -> ShortByteString
toShort b = ShortByteString (ByteArray (unsafeCoerce# (BI.toHostBytes b)))

fromShort :: ShortByteString -> B.ByteString
fromShort (ShortByteString (ByteArray a)) = BI.fromHostBytes (unsafeCoerce# a)

both :: (B.ByteString, B.ByteString) -> (ShortByteString, ShortByteString)
both (a, b) = (toShort a, toShort b)

onFirst :: (a -> b) -> (a, c) -> (b, c)
onFirst f (a, b) = (f a, b)

emptyError :: String -> a
emptyError name = error ("Data.ByteString.Short." ++ name ++ ": empty ShortByteString")

indexError :: Int -> Int -> a
indexError i n =
  error
    ("Data.ByteString.Short.index: error in array index: " ++ show i ++ " not in range [0.." ++ show n ++ "]")

empty :: ShortByteString
empty = toShort B.empty

(!?) :: ShortByteString -> Int -> Maybe Word8
(!?) = indexMaybe

all, any :: (Word8 -> Bool) -> ShortByteString -> Bool
all x y = B.all x (fromShort y)
any x y = B.any x (fromShort y)

append :: ShortByteString -> ShortByteString -> ShortByteString
append x y = toShort (B.append (fromShort x) (fromShort y))

break, breakEnd, span, spanEnd, partition :: (Word8 -> Bool) -> ShortByteString -> (ShortByteString, ShortByteString)
break x y = both (B.break x (fromShort y))
breakEnd x y = both (B.breakEnd x (fromShort y))
span x y = both (B.span x (fromShort y))
spanEnd x y = both (B.spanEnd x (fromShort y))
partition x y = both (B.partition x (fromShort y))

breakSubstring :: ShortByteString -> ShortByteString -> (ShortByteString, ShortByteString)
breakSubstring x y = both (B.breakSubstring (fromShort x) (fromShort y))

concat :: [ShortByteString] -> ShortByteString
concat x = toShort (B.concat (P.map fromShort x))

cons :: Word8 -> ShortByteString -> ShortByteString
cons x y = toShort (B.cons x (fromShort y))

count :: Word8 -> ShortByteString -> Int
count x y = B.count x (fromShort y)

drop, dropEnd, take, takeEnd :: Int -> ShortByteString -> ShortByteString
drop x y = toShort (B.drop x (fromShort y))
dropEnd x y = toShort (B.dropEnd x (fromShort y))
take x y = toShort (B.take x (fromShort y))
takeEnd x y = toShort (B.takeEnd x (fromShort y))

dropWhile, dropWhileEnd, takeWhile, takeWhileEnd, filter :: (Word8 -> Bool) -> ShortByteString -> ShortByteString
dropWhile x y = toShort (B.dropWhile x (fromShort y))
dropWhileEnd x y = toShort (B.dropWhileEnd x (fromShort y))
takeWhile x y = toShort (B.takeWhile x (fromShort y))
takeWhileEnd x y = toShort (B.takeWhileEnd x (fromShort y))
filter x y = toShort (B.filter x (fromShort y))

elem :: Word8 -> ShortByteString -> Bool
elem x y = B.elem x (fromShort y)

elemIndex :: Word8 -> ShortByteString -> Maybe Int
elemIndex x y = B.elemIndex x (fromShort y)

elemIndices :: Word8 -> ShortByteString -> [Int]
elemIndices x y = B.elemIndices x (fromShort y)

find :: (Word8 -> Bool) -> ShortByteString -> Maybe Word8
find x y = B.find x (fromShort y)

findIndex :: (Word8 -> Bool) -> ShortByteString -> Maybe Int
findIndex x y = B.findIndex x (fromShort y)

findIndices :: (Word8 -> Bool) -> ShortByteString -> [Int]
findIndices x y = B.findIndices x (fromShort y)

foldl, foldl' :: (a -> Word8 -> a) -> a -> ShortByteString -> a
foldl x y z = B.foldl x y (fromShort z)
foldl' x y z = B.foldl' x y (fromShort z)

foldr, foldr' :: (Word8 -> a -> a) -> a -> ShortByteString -> a
foldr x y z = B.foldr x y (fromShort z)
foldr' x y z = B.foldr' x y (fromShort z)

foldl1, foldl1', foldr1, foldr1' :: (Word8 -> Word8 -> Word8) -> ShortByteString -> Word8
foldl1 x y = if null y then emptyError "foldl1" else B.foldl1 x (fromShort y)
foldl1' x y = if null y then emptyError "foldl1'" else B.foldl1' x (fromShort y)
foldr1 x y = if null y then emptyError "foldr1" else B.foldr1 x (fromShort y)
foldr1' x y = if null y then emptyError "foldr1'" else B.foldr1' x (fromShort y)

head, last :: ShortByteString -> Word8
head x = if null x then emptyError "head" else B.head (fromShort x)
last x = if null x then emptyError "last" else B.last (fromShort x)

index :: ShortByteString -> Int -> Word8
index x y = if y < 0 || y >= length x then indexError y (length x) else B.index (fromShort x) y

indexMaybe :: ShortByteString -> Int -> Maybe Word8
indexMaybe x y = B.indexMaybe (fromShort x) y

init, tail, reverse :: ShortByteString -> ShortByteString
init x = if null x then emptyError "init" else toShort (B.init (fromShort x))
tail x = if null x then emptyError "tail" else toShort (B.tail (fromShort x))
reverse x = toShort (B.reverse (fromShort x))

intercalate :: ShortByteString -> [ShortByteString] -> ShortByteString
intercalate x y = toShort (B.intercalate (fromShort x) (P.map fromShort y))

isInfixOf, isPrefixOf, isSuffixOf :: ShortByteString -> ShortByteString -> Bool
isInfixOf x y = B.isInfixOf (fromShort x) (fromShort y)
isPrefixOf x y = B.isPrefixOf (fromShort x) (fromShort y)
isSuffixOf x y = B.isSuffixOf (fromShort x) (fromShort y)

isValidUtf8, null :: ShortByteString -> Bool
isValidUtf8 x = B.isValidUtf8 (fromShort x)
null x = B.null (fromShort x)

length :: ShortByteString -> Int
length x = B.length (fromShort x)

map :: (Word8 -> Word8) -> ShortByteString -> ShortByteString
map x y = toShort (B.map x (fromShort y))

pack :: [Word8] -> ShortByteString
pack x = toShort (B.pack x)

replicate :: Int -> Word8 -> ShortByteString
replicate x y = toShort (B.replicate x y)

singleton :: Word8 -> ShortByteString
singleton x = toShort (B.singleton x)

snoc :: ShortByteString -> Word8 -> ShortByteString
snoc x y = toShort (B.snoc (fromShort x) y)

split :: Word8 -> ShortByteString -> [ShortByteString]
split x y = P.map toShort (B.split x (fromShort y))

splitAt :: Int -> ShortByteString -> (ShortByteString, ShortByteString)
splitAt x y = both (B.splitAt x (fromShort y))

splitWith :: (Word8 -> Bool) -> ShortByteString -> [ShortByteString]
splitWith x y = P.map toShort (B.splitWith x (fromShort y))

stripPrefix, stripSuffix :: ShortByteString -> ShortByteString -> Maybe ShortByteString
stripPrefix x y = fmap toShort (B.stripPrefix (fromShort x) (fromShort y))
stripSuffix x y = fmap toShort (B.stripSuffix (fromShort x) (fromShort y))

uncons :: ShortByteString -> Maybe (Word8, ShortByteString)
uncons x = fmap (fmap toShort) (B.uncons (fromShort x))

unfoldr :: (a -> Maybe (Word8, a)) -> a -> ShortByteString
unfoldr x y = toShort (B.unfoldr x y)

unfoldrN :: Int -> (a -> Maybe (Word8, a)) -> a -> (ShortByteString, Maybe a)
unfoldrN x y z = onFirst toShort (B.unfoldrN x y z)

unpack :: ShortByteString -> [Word8]
unpack x = B.unpack (fromShort x)

unsnoc :: ShortByteString -> Maybe (ShortByteString, Word8)
unsnoc x = fmap (onFirst toShort) (B.unsnoc (fromShort x))

#ifdef MIMOID_FFI
packCString :: CString -> IO ShortByteString
packCString p = fmap toShort (B.packCString p)

packCStringLen :: CStringLen -> IO ShortByteString
packCStringLen p = fmap toShort (B.packCStringLen p)

useAsCString :: ShortByteString -> (CString -> IO a) -> IO a
useAsCString b = B.useAsCString (fromShort b)

useAsCStringLen :: ShortByteString -> (CStringLen -> IO a) -> IO a
useAsCStringLen b = B.useAsCStringLen (fromShort b)
#endif
