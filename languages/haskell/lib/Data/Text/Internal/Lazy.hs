{-# LANGUAGE BangPatterns #-}
-- The representation of lazy text (ADR 0198), after Data.Text.Internal.Lazy of text 2.1.3 (see
-- NOTICE).
module Data.Text.Internal.Lazy
  ( Text (..)
  , LazyText
  , chunk
  , empty
  , foldrChunks
  , foldlChunks
  , strictInvariant
  , lazyInvariant
  , showStructure
  , defaultChunkSize
  , smallChunkSize
  , chunkOverhead
  , equal
  ) where

import qualified Data.Text as T
import qualified Data.Text.Internal as T

-- No chunk is empty.
data Text = Empty | Chunk !T.Text Text

type LazyText = Text

strictInvariant :: Text -> Bool
strictInvariant Empty = True
strictInvariant x@(Chunk c cs)
  | T.lengthBytes c > 0 = strictInvariant cs
  | otherwise = error ("Data.Text.Lazy: invariant violation: " ++ showStructure x)

lazyInvariant :: Text -> Text
lazyInvariant Empty = Empty
lazyInvariant x@(Chunk c cs)
  | T.lengthBytes c > 0 = Chunk c (lazyInvariant cs)
  | otherwise = error ("Data.Text.Lazy: invariant violation: " ++ showStructure x)

showStructure :: Text -> String
showStructure Empty = "Empty"
showStructure (Chunk t Empty) = "Chunk " ++ show t ++ " Empty"
showStructure (Chunk t ts) = "Chunk " ++ show t ++ " (" ++ showStructure ts ++ ")"

chunk :: T.Text -> Text -> Text
chunk t ts = if T.null t then ts else Chunk t ts

empty :: Text
empty = Empty

foldrChunks :: (T.Text -> a -> a) -> a -> Text -> a
foldrChunks f z = go
  where
    go Empty = z
    go (Chunk c cs) = f c (go cs)

foldlChunks :: (a -> T.Text -> a) -> a -> Text -> a
foldlChunks f z = go z
  where
    go !a Empty = a
    go !a (Chunk c cs) = go (f a c) cs

-- The numbers of bytes that make a block of 16384 and of 128 bytes in GHC.
defaultChunkSize, smallChunkSize, chunkOverhead :: Int
defaultChunkSize = 16384 - chunkOverhead
smallChunkSize = 128 - chunkOverhead
chunkOverhead = 16

equal :: Text -> Text -> Bool
equal Empty Empty = True
equal (Chunk a as) (Chunk b bs) =
  let la = T.lengthBytes a
      lb = T.lengthBytes b
      n = min la lb
  in T.slice 0 n a == T.slice 0 n b
       && equal (chunk (T.slice n (la - n) a) as) (chunk (T.slice n (lb - n) b) bs)
equal _ _ = False
