{-# LANGUAGE BangPatterns #-}
-- Functions on the bytes of Text (ADR 0049). Offsets and lengths count bytes from the
-- start of the text, and must fall on character boundaries.
module Data.Text.Unsafe
  ( Iter (..)
  , iter
  , iterArray
  , iter_
  , reverseIter
  , reverseIterArray
  , reverseIter_
  , unsafeHead
  , unsafeTail
  , lengthWord8
  , takeWord8
  , dropWord8
  , unsafeDupablePerformIO
  , inlineInterleaveST
  , inlinePerformIO
  ) where

import Control.Monad.ST (ST)
import Control.Monad.ST.Unsafe (unsafeInterleaveST)
import Data.Bits ((.&.))
import Data.Text.Array (Array, byteAt)
import Data.Text.Internal
import System.IO.Unsafe (unsafeDupablePerformIO)

inlineInterleaveST :: ST s a -> ST s a
inlineInterleaveST = unsafeInterleaveST

inlinePerformIO :: IO a -> a
inlinePerformIO = unsafeDupablePerformIO

data Iter = Iter !Char !Int deriving (Show)

-- The character at byte `i` of the text, and the number of its bytes.
iter :: Text -> Int -> Iter
iter (Text a off _) i = case decodeAt a (off + i) of (c, d) -> Iter c d

lengthWord8 :: Text -> Int
lengthWord8 (Text _ _ len) = len

takeWord8 :: Int -> Text -> Text
takeWord8 n t = slice 0 n t

dropWord8 :: Int -> Text -> Text
dropWord8 n t@(Text _ _ len) = slice n (len - n) t

iterArray :: Array -> Int -> Iter
iterArray a i = case decodeAt a i of (c, d) -> Iter c d

iter_ :: Text -> Int -> Int
iter_ t i = case iter t i of Iter _ d -> d

-- The character whose last byte is at byte `i`, and the number of its bytes, less than 0.
reverseIter :: Text -> Int -> Iter
reverseIter (Text a off _) i = reverseIterArray a (off + i)

reverseIterArray :: Array -> Int -> Iter
reverseIterArray a !i = go i
  where
    go j
      | byteAt a j .&. 192 == 128 = go (j - 1)
      | otherwise = Iter (fst (decodeAt a j)) (j - i - 1)

reverseIter_ :: Text -> Int -> Int
reverseIter_ t i = case reverseIter t i of Iter _ d -> d

unsafeHead :: Text -> Char
unsafeHead (Text a off _) = fst (decodeAt a off)

unsafeTail :: Text -> Text
unsafeTail t@(Text a off len) = case decodeAt a off of (_, d) -> slice d (len - d) t
