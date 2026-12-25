{-# LANGUAGE TypeFamilies #-}
{-# LANGUAGE NoMonoLocalBinds #-}
-- The representation of Text (ADR 0049), as in version 2 of the text package: UTF-8
-- bytes in an array, with the offset of the first byte and the number of bytes.
module Data.Text.Internal
  ( Text (..)
  , StrictText
  , text
  , textP
  , firstf
  , mul
  , mul32
  , mul64
  , showText
  , singleton
  , safe
  , empty
  , append
  , pack
  , fromUtf8Bytes
  , utf8Bytes
  , encodeChar
  , decodeAt
  , slice
  , concatTexts
  , unlinesTexts
  , lengthBytes
  , packChunk
  , unpackOnto
  , intercalateTexts
  ) where

import Data.Bits ((.&.), (.|.), shiftL, shiftR)
import qualified Data.ByteString.Internal as B
import Data.Int (Int32, Int64)
import Data.String (IsString (..))
import Data.Text.Array (Array, arrayOfBytes, byteAt, bytesOfArray)
import GHC.IsList (IsList (..))

infixl 7 `mul`, `mul32`, `mul64`

prim'runIO :: IO a -> a
prim'seq :: a -> b -> b

data Text = Text Array Int Int

type StrictText = Text

empty :: Text
empty = fromUtf8Bytes []

-- A text of the bytes, which must be UTF-8.
fromUtf8Bytes :: [Int] -> Text
fromUtf8Bytes bs = case B.fromBytes bs of B.BytesSlice a off n -> Text (arrayOfBytes a) off n

utf8Bytes :: Text -> [Int]
utf8Bytes (Text a off len) = go off
  where
    end = off + len
    go i = if i >= end then [] else byteAt a i : go (i + 1)

-- The UTF-8 bytes of a character, onto `rest`. A surrogate code point becomes
-- U+FFFD, as in `pack` of the text package.
encodeChar :: Char -> [Int] -> [Int]
encodeChar c rest
  | n < 128 = n : rest
  | n < 2048 = (192 .|. shiftR n 6) : cont 0 : rest
  | n >= 55296 && n <= 57343 = 239 : 191 : 189 : rest
  | n < 65536 = (224 .|. shiftR n 12) : cont 6 : cont 0 : rest
  | otherwise = (240 .|. shiftR n 18) : cont 12 : cont 6 : cont 0 : rest
  where
    n = prim'ord c
    cont s = 128 .|. (shiftR n s .&. 63)

-- The character whose UTF-8 bytes start at index `i` of the array, and the number of
-- its bytes. The bytes must be UTF-8.
decodeAt :: Array -> Int -> (Char, Int)
decodeAt a i
  | b0 < 128 = (prim'chr b0, 1)
  | b0 < 224 = (prim'chr (shiftL (b0 .&. 31) 6 .|. cont 1), 2)
  | b0 < 240 = (prim'chr (shiftL (b0 .&. 15) 12 .|. shiftL (cont 1) 6 .|. cont 2), 3)
  | otherwise = (prim'chr (shiftL (b0 .&. 7) 18 .|. shiftL (cont 1) 12 .|. shiftL (cont 2) 6 .|. cont 3), 4)
  where
    b0 = byteAt a i
    cont k = byteAt a (i + k) .&. 63

-- `n` bytes of a text from byte `from` of the text, sharing its array.
slice :: Int -> Int -> Text -> Text
slice from n (Text a off _) = Text a (off + from) n

-- The texts one after another in a new array.
concatTexts :: [Text] -> Text
concatTexts ts =
  let total = sumLenTexts 0 ts
      a = B.createBytes total (\d -> prim'seq (copyAllTexts d 0 ts) (return ()))
  in Text (arrayOfBytes a) 0 total

sumLenTexts :: Int -> [Text] -> Int
sumLenTexts acc [] = acc
sumLenTexts acc (Text _ _ len : rest) =
  let acc' = acc + len
  in prim'seq acc' (sumLenTexts acc' rest)

copyAllTexts :: B.Bytes -> Int -> [Text] -> ()
copyAllTexts _ _ [] = ()
copyAllTexts d at (Text src off len : rest) =
  let at' = at + len
  in prim'seq at' (prim'seq (prim'runIO (B.copyRaw d at (bytesOfArray src) off len)) (copyAllTexts d at' rest))

-- Each text followed by `sep`, concatenated in a single allocation without doubling the list.
unlinesTexts :: Text -> [Text] -> Text
unlinesTexts _ [] = empty
unlinesTexts (Text sepSrc sepOff sepLen) ts =
  let total = sumLenSep sepLen 0 ts
      sepBytes = bytesOfArray sepSrc
      a = B.createBytes total (\d -> prim'seq (copyAllSep d sepBytes sepOff sepLen 0 ts) (return ()))
  in Text (arrayOfBytes a) 0 total

sumLenSep :: Int -> Int -> [Text] -> Int
sumLenSep _ acc [] = acc
sumLenSep sepLen acc (Text _ _ len : rest) =
  let acc' = acc + len + sepLen
  in prim'seq acc' (sumLenSep sepLen acc' rest)

copyAllSep :: B.Bytes -> B.Bytes -> Int -> Int -> Int -> [Text] -> ()
copyAllSep _ _ _ _ _ [] = ()
copyAllSep d sepBytes sepOff sepLen at (Text src off len : rest) =
  let at1 = at + len
      at2 = at1 + sepLen
  in prim'seq at1
       (prim'seq at2
         (prim'seq (prim'runIO (B.copyRaw d at (bytesOfArray src) off len))
           (prim'seq (prim'runIO (B.copyRaw d at1 sepBytes sepOff sepLen))
             (copyAllSep d sepBytes sepOff sepLen at2 rest))))

-- Texts separated by `sep`, concatenated in a single allocation without doubling the list.
intercalateTexts :: Text -> [Text] -> Text
intercalateTexts _ [] = empty
intercalateTexts _ [t] = t
intercalateTexts (Text sepSrc sepOff sepLen) (Text firstSrc firstOff firstLen : more) =
  let total = sumLenSep sepLen firstLen more
      sepBytes = bytesOfArray sepSrc
      a = B.createBytes total (\d ->
        let at0 = firstLen
        in prim'seq at0
             (prim'seq (prim'runIO (B.copyRaw d 0 (bytesOfArray firstSrc) firstOff firstLen))
               (prim'seq (copyRestSep d sepBytes sepOff sepLen at0 more) (return ()))))
  in Text (arrayOfBytes a) 0 total

copyRestSep :: B.Bytes -> B.Bytes -> Int -> Int -> Int -> [Text] -> ()
copyRestSep _ _ _ _ _ [] = ()
copyRestSep d sepBytes sepOff sepLen at (Text src off len : rest) =
  let at1 = at + sepLen
      at2 = at1 + len
  in prim'seq at1
       (prim'seq at2
         (prim'seq (prim'runIO (B.copyRaw d at sepBytes sepOff sepLen))
           (prim'seq (prim'runIO (B.copyRaw d at1 (bytesOfArray src) off len))
             (copyRestSep d sepBytes sepOff sepLen at2 rest))))

append :: Text -> Text -> Text
append a b = concatTexts [a, b]

pack :: String -> Text
pack s = fromUtf8Bytes (foldr encodeChar [] s)

singleton :: Char -> Text
singleton c = pack [c]

-- A surrogate code point is not a character of a text.
safe :: Char -> Char
safe c = if prim'ord c >= 55296 && prim'ord c <= 57343 then prim'chr 65533 else c

showText :: Text -> String
showText (Text a off n) =
  "Text " ++ show (utf8Bytes (Text a off n)) ++ " " ++ show off ++ " " ++ show n

lengthBytes :: Text -> Int
lengthBytes (Text _ _ n) = n

-- The characters up to a text of `limit` bytes, and the rest. The text ends when 3 bytes or
-- fewer would be left, as a buffer of `limit` bytes does in the text package.
packChunk :: Int -> String -> (Text, String)
packChunk limit = go 0 []
  where
    go i done cs = case cs of
      c : rest
        | i + 3 < limit ->
            let c' = safe c
                i' = i + utf8Size (prim'ord c')
            in i' `prim'seq` go i' (c' : done) rest
      _ -> (pack (reverse done), cs)

utf8Size :: Int -> Int
utf8Size n
  | n < 128 = 1
  | n < 2048 = 2
  | n < 65536 = 3
  | otherwise = 4

unpackOnto :: Text -> String -> String
unpackOnto (Text a off n) rest = go off
  where
    end = off + n
    go i
      | i >= end = rest
      | otherwise = case decodeAt a i of (c, d) -> c : go (i + d)

-- A text of no bytes does not keep the array.
text, textP :: Array -> Int -> Int -> Text
text a off n = if n == 0 then empty else Text a off n
textP = text

firstf :: (a -> c) -> Maybe (a, b) -> Maybe (c, b)
firstf f = fmap (\(a, b) -> (f a, b))

mul :: Int -> Int -> Int
mul = within

mul32 :: Int32 -> Int32 -> Int32
mul32 = within

mul64 :: Int64 -> Int64 -> Int64
mul64 = within

within :: (Integral a, Bounded a) => a -> a -> a
within a b =
  let p = toInteger a * toInteger b
      r = fromInteger p `asTypeOf` a
  in if toInteger r == p && r /= minBound then r else error "overflow"

instance Eq Text where
  a == b = lengthBytes a == lengthBytes b && utf8Bytes a == utf8Bytes b

instance Ord Text where
  compare a b = compare (utf8Bytes a) (utf8Bytes b)

instance Show Text where
  showsPrec d t = showsPrec d (unpacked t)

instance Read Text where
  readsPrec d s = [(pack x, rest) | (x, rest) <- readsPrec d s]

instance Semigroup Text where
  a <> b = concatTexts [a, b]
  stimes n t
    | n < 0 = error "Data.Text.stimes: given number is negative!"
    | toInteger n > toInteger (maxBound :: Int) =
        error "Data.Text.stimes: given number does not fit into an Int!"
    | otherwise = concatTexts (replicate (fromIntegral n) t)

instance Monoid Text where
  mempty = empty
  mconcat = concatTexts

instance IsString Text where
  fromString s = pack s

instance IsList Text where
  type Item Text = Char
  fromList = pack
  toList = unpacked

unpacked :: Text -> String
unpacked t = unpackOnto t ""
