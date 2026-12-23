-- Functions on the bytes of Text (ADR 0049). Offsets and lengths count bytes from the
-- start of the text, and must fall on character boundaries.
module Data.Text.Unsafe
  ( Iter (..)
  , iter
  , lengthWord8
  , takeWord8
  , dropWord8
  , unsafeDupablePerformIO
  ) where

import System.IO.Unsafe (unsafeDupablePerformIO)
import Data.Text.Internal

data Iter = Iter !Char !Int

-- The character at byte `i` of the text, and the number of its bytes.
iter :: Text -> Int -> Iter
iter (Text a off _) i = case decodeAt a (off + i) of (c, d) -> Iter c d

lengthWord8 :: Text -> Int
lengthWord8 (Text _ _ len) = len

takeWord8 :: Int -> Text -> Text
takeWord8 n t = slice 0 n t

dropWord8 :: Int -> Text -> Text
dropWord8 n t@(Text _ _ len) = slice n (len - n) t
