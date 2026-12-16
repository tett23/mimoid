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
  ) where

import Prelude hiding (null, length, break, concat, concatMap, replicate, unlines, foldl')
import qualified Prelude as P
import Data.Bits ((.&.))
import qualified Data.Char as C
import Data.String (IsString (..))
import Data.Text.Array (unsafeIndex)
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
length (Text a off len) = go off 0
  where
    end = off + len
    go i n
      | i >= end = n
      | unsafeIndex a i .&. 192 == 128 = go (i + 1) n
      | otherwise = go (i + 1) (n + 1)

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
intercalate _ [] = empty
intercalate sep (t:ts) = concatTexts (t : P.concatMap (\x -> [sep, x]) ts)

replicate :: Int -> Text -> Text
replicate n t = concatTexts (P.replicate n t)

unlines :: [Text] -> Text
unlines ts = concatTexts (P.concatMap (\t -> [t, newline]) ts)
  where
    newline = pack "\n"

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
