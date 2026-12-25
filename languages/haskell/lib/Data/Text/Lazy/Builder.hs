{-# LANGUAGE BangPatterns #-}
-- Builders of lazy text (ADR 0049, ADR 0198): a tree of texts, which is written into the chunks
-- of a lazy text. The chunks end where those of text 2.1.3 do: a part begins a new chunk if it
-- does not fit into the rest of the chunk.
--
-- Only the base library sees `number` (`library_only` in `infer/exports.rs`).
module Data.Text.Lazy.Builder
  ( Builder
  , LazyTextBuilder
  , toLazyText
  , toLazyTextWith
  , fromText
  , fromLazyText
  , fromString
  , singleton
  , flush
  , number
  ) where

import qualified Data.ByteString.Internal as B
import qualified Data.String as S
import Data.Text.Array (arrayOfBytes, bytesOfArray)
import qualified Data.Text.Internal as T
import qualified Data.Text.Internal.Lazy as L
import Data.Text.Lazy ()

prim'runIO :: IO a -> a
prim'seq :: a -> b -> b
prim'bytesNew :: Int -> IO B.Bytes

data Builder
  = Empty
  | Append Builder Builder
  -- A text, if the chunk has room for the number of bytes.
  | Small !Int T.Text
  | String String
  -- Chunks of their own.
  | Chunks [T.Text]

type LazyTextBuilder = Builder

instance Semigroup Builder where
  Empty <> b = b
  a <> b = Append a b

instance Monoid Builder where
  mempty = Empty

instance S.IsString Builder where
  fromString = fromString

instance Show Builder where
  show b = show (whole b)

instance Eq Builder where
  a == b = L.equal (toLazyText a) (toLazyText b)

instance Ord Builder where
  compare a b = compare (whole a) (whole b)

whole :: Builder -> String
whole b = L.foldrChunks T.unpackOnto "" (toLazyText b)

singleton :: Char -> Builder
singleton c = Small 4 (T.singleton c)

fromText :: T.Text -> Builder
fromText t
  | n == 0 = Empty
  | n <= 128 = Small n t
  | otherwise = Chunks [t]
  where
    n = T.lengthBytes t

-- A text that is in one chunk, of any length.
number :: String -> Builder
number s = let t = T.pack s in Small (T.lengthBytes t) t

fromString :: String -> Builder
fromString = String

fromLazyText :: L.Text -> Builder
fromLazyText t = Chunks (L.foldrChunks (:) [] t)

-- Ends the chunk.
flush :: Builder
flush = Chunks []

toLazyText :: Builder -> L.Text
toLazyText = toLazyTextWith L.smallChunkSize

toLazyTextWith :: Int -> Builder -> L.Text
toLazyTextWith size b = fresh size (\buf -> write buf 0 0 size b [])

-- What `next` does with new bytes.
fresh :: Int -> (B.Bytes -> a) -> a
fresh size next = case prim'runIO (prim'bytesNew size) of buf -> buf `prim'seq` next buf

-- Writes the builder and those after it. The chunk is the bytes of `buf` from `from` to `to`,
-- and the bytes up to `end` are free. Another chunk can follow in the same bytes.
write :: B.Bytes -> Int -> Int -> Int -> Builder -> [Builder] -> L.Text
write buf !from !to !end b bs = case b of
  Empty -> continue buf from to bs
  Append x y -> write buf from to end x (y : bs)
  Small n t
    | n > end - to ->
        finish buf from to
          (let size = max n L.smallChunkSize in fresh size (\buf' -> small buf' 0 0 size t))
    | otherwise -> small buf from to end t
  String s -> string buf from to end s
  Chunks ts -> finish buf from to (foldr L.chunk (continue buf to to bs) ts)
  where
    continue buf' from' to' rest = case rest of
      [] -> finish buf' from' to' L.Empty
      x : xs -> write buf' from' to' end x xs
    continueAt end' buf' from' to' = case bs of
      [] -> finish buf' from' to' L.Empty
      x : xs -> write buf' from' to' end' x xs
    small buf' from' to' end' (T.Text a off n) =
      prim'seq (prim'runIO (B.copyRaw buf' to' (bytesOfArray a) off n))
        (continueAt end' buf' from' (to' + n))
    string buf' !from' !to' !end' s = case s of
      [] -> continueAt end' buf' from' to'
      c : cs
        | end' - to' <= 3 ->
            finish buf' from' to' (fresh L.smallChunkSize (\new -> string new 0 0 L.smallChunkSize s))
        | otherwise -> string buf' from' (poke buf' to' (T.encodeChar c [])) end' cs
    poke _ !to' [] = to'
    poke buf' !to' (x : xs) = prim'seq (prim'runIO (B.pokeBytes buf' to' x)) (poke buf' (to' + 1) xs)

finish :: B.Bytes -> Int -> Int -> L.Text -> L.Text
finish buf from to rest = L.chunk (T.Text (arrayOfBytes buf) from (to - from)) rest
