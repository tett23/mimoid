-- The representation of Text (ADR 0049), as in version 2 of the text package: UTF-8
-- bytes in an array, with the offset of the first byte and the number of bytes.
module Data.Text.Internal
  ( Text (..)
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
  , intercalateTexts
  ) where

import Data.Bits ((.&.), (.|.), shiftL, shiftR)
import qualified Data.ByteString.Internal as B
import Data.Text.Array (Array, byteAt, fromByteString, toByteString)

prim'runIO :: IO a -> a
prim'seq :: a -> b -> b

data Text = Text Array Int Int

empty :: Text
empty = fromUtf8Bytes []

-- A text of the bytes, which must be UTF-8.
fromUtf8Bytes :: [Int] -> Text
fromUtf8Bytes bs = let a = B.fromBytes bs in Text (fromByteString a) 0 (B.length a)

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
      a = B.unsafeCreate total (\d -> prim'seq (copyAllTexts d 0 ts) (return ()))
  in Text (fromByteString a) 0 total

sumLenTexts :: Int -> [Text] -> Int
sumLenTexts acc [] = acc
sumLenTexts acc (Text _ _ len : rest) =
  let acc' = acc + len
  in prim'seq acc' (sumLenTexts acc' rest)

copyAllTexts :: B.ByteString -> Int -> [Text] -> ()
copyAllTexts _ _ [] = ()
copyAllTexts d at (Text src off len : rest) =
  let at' = at + len
  in prim'seq at' (prim'seq (prim'runIO (B.copyBytes d at (toByteString src) off len)) (copyAllTexts d at' rest))

-- Each text followed by `sep`, concatenated in a single allocation without doubling the list.
unlinesTexts :: Text -> [Text] -> Text
unlinesTexts _ [] = empty
unlinesTexts (Text sepSrc sepOff sepLen) ts =
  let total = sumLenSep sepLen 0 ts
      sepBytes = toByteString sepSrc
      a = B.unsafeCreate total (\d -> prim'seq (copyAllSep d sepBytes sepOff sepLen 0 ts) (return ()))
  in Text (fromByteString a) 0 total

sumLenSep :: Int -> Int -> [Text] -> Int
sumLenSep _ acc [] = acc
sumLenSep sepLen acc (Text _ _ len : rest) =
  let acc' = acc + len + sepLen
  in prim'seq acc' (sumLenSep sepLen acc' rest)

copyAllSep :: B.ByteString -> B.ByteString -> Int -> Int -> Int -> [Text] -> ()
copyAllSep _ _ _ _ _ [] = ()
copyAllSep d sepBytes sepOff sepLen at (Text src off len : rest) =
  let at1 = at + len
      at2 = at1 + sepLen
  in prim'seq at1
       (prim'seq at2
         (prim'seq (prim'runIO (B.copyBytes d at (toByteString src) off len))
           (prim'seq (prim'runIO (B.copyBytes d at1 sepBytes sepOff sepLen))
             (copyAllSep d sepBytes sepOff sepLen at2 rest))))

-- Texts separated by `sep`, concatenated in a single allocation without doubling the list.
intercalateTexts :: Text -> [Text] -> Text
intercalateTexts _ [] = empty
intercalateTexts _ [t] = t
intercalateTexts (Text sepSrc sepOff sepLen) (Text firstSrc firstOff firstLen : more) =
  let total = sumLenSep sepLen firstLen more
      sepBytes = toByteString sepSrc
      a = B.unsafeCreate total (\d ->
        let at0 = firstLen
        in prim'seq at0
             (prim'seq (prim'runIO (B.copyBytes d 0 (toByteString firstSrc) firstOff firstLen))
               (prim'seq (copyRestSep d sepBytes sepOff sepLen at0 more) (return ()))))
  in Text (fromByteString a) 0 total

copyRestSep :: B.ByteString -> B.ByteString -> Int -> Int -> Int -> [Text] -> ()
copyRestSep _ _ _ _ _ [] = ()
copyRestSep d sepBytes sepOff sepLen at (Text src off len : rest) =
  let at1 = at + sepLen
      at2 = at1 + len
  in prim'seq at1
       (prim'seq at2
         (prim'seq (prim'runIO (B.copyBytes d at sepBytes sepOff sepLen))
           (prim'seq (prim'runIO (B.copyBytes d at1 (toByteString src) off len))
             (copyRestSep d sepBytes sepOff sepLen at2 rest))))

append :: Text -> Text -> Text
append a b = concatTexts [a, b]

pack :: String -> Text
pack s = fromUtf8Bytes (foldr encodeChar [] s)
