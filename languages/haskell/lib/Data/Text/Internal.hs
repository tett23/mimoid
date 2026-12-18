-- The representation of Text (ADR 0049), as in version 2 of the text package: UTF-8
-- bytes in an array, with the offset of the first byte and the number of bytes.
module Data.Text.Internal
  ( Text (..)
  , empty
  , fromUtf8Bytes
  , utf8Bytes
  , encodeChar
  , decodeAt
  , slice
  , concatTexts
  ) where

import Data.Bits ((.&.), (.|.), shiftL, shiftR)
import qualified Data.ByteString.Internal as B
import Data.Text.Array (Array, fromByteString, toByteString, unsafeIndex)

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
    go i = if i >= end then [] else unsafeIndex a i : go (i + 1)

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
    b0 = unsafeIndex a i
    cont k = unsafeIndex a (i + k) .&. 63

-- `n` bytes of a text from byte `from` of the text, sharing its array.
slice :: Int -> Int -> Text -> Text
slice from n (Text a off _) = Text a (off + from) n

-- The texts one after another in a new array.
concatTexts :: [Text] -> Text
concatTexts ts =
  let total = foldr (\(Text _ _ len) acc -> len + acc) 0 ts
      a = B.unsafeCreate total (\d -> copyAll d 0 ts)
  in Text (fromByteString a) 0 total
  where
    copyAll _ _ [] = return ()
    copyAll d at (Text src off len : rest) = B.copyBytes d at (toByteString src) off len >> copyAll d (at + len) rest
