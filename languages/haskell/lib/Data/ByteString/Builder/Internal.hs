{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE MagicHash #-}
{-# LANGUAGE RankNTypes #-}
{-# LANGUAGE TypeFamilies #-}
{-# LANGUAGE NoMonoLocalBinds #-}
-- Builders of byte strings (ADR 0101, ADR 0132, ADR 0198): a tree of bytes, which is written
-- into the chunks of a lazy byte string. The chunks end where those of bytestring 0.12.2.0 do:
-- a part begins a new chunk if its largest size does not fit into the rest of the chunk.
module Data.ByteString.Builder.Internal
  ( Builder (..)
  , BufferRange (..)
  , BuildSignal
  , BuildStep
  , builder
  , bufferFull
  , done
  , insertChunk
  , flush
  , ensureFree
  , byteString
  , byteStringCopy
  , byteStringInsert
  , byteStringThreshold
  , charUtf8
  , stringUtf8
  , toLazyByteString
  ) where

import Data.Bits (shiftR, (.&.), (.|.))
import qualified Data.ByteString.Internal as S
import qualified Data.ByteString.Lazy.Internal as L
import Data.String (IsString (..))
import Foreign.Ptr (Ptr (..))
import GHC.Exts (Addr# (..), Any, Int (..), MutableArray#, RealWorld, unsafeCoerce#)
import GHC.IsList (IsList (..))
import GHC.Word (Word8)

prim'seq :: a -> b -> b
prim'runIO :: IO a -> a
prim'bytesNew :: Int -> IO S.Bytes
prim'arrayNew :: Int -> a -> IO (MutableArray# RealWorld Any)

-- The free part of a chunk.
data BufferRange = BufferRange !(Ptr Word8) !(Ptr Word8)

data BuildSignal a
  = Done !(Ptr Word8) a
  | BufferFull !Int !(Ptr Word8) (BuildStep a)
  | InsertChunk !(Ptr Word8) !S.ByteString (BuildStep a)

type BuildStep a = BufferRange -> IO (BuildSignal a)

-- Data.ByteString.Builder exports the type without the constructors.
data Builder
  = BEmpty
  | BByte Int
  | BWord16BE Int
  | BWord32BE Int
  | BWord64BE Int
  -- These bytes, if the chunk has room for the first number of bytes.
  | BSmall Int [Int]
  -- A chunk of its own if there are more bytes than the first number.
  | BBytes Int S.ByteString
  | BAppend Builder Builder
  | BStep (forall r. BuildStep r -> BuildStep r)

builder :: (forall r. BuildStep r -> BuildStep r) -> Builder
builder f = BStep f

bufferFull :: Int -> Ptr Word8 -> BuildStep a -> BuildSignal a
bufferFull = BufferFull

done :: Ptr Word8 -> a -> BuildSignal a
done = Done

insertChunk :: Ptr Word8 -> S.ByteString -> BuildStep a -> BuildSignal a
insertChunk = InsertChunk

instance Semigroup Builder where
  BEmpty <> b = b
  a <> b = BAppend a b
  stimes n b
    | n < 0 = error "stimes @Builder: non-negative multiplier expected"
    | otherwise = go n
    where
      go k = if k == 0 then BEmpty else b <> go (k - 1)

instance Monoid Builder where
  mempty = BEmpty

instance Show Builder where
  show b = show (toLazyByteString b)

instance IsString Builder where
  fromString = stringUtf8

instance IsList Builder where
  type Item Builder = Word8
  fromList ws = L.foldrChunks (\b rest -> byteString b <> rest) BEmpty (L.packBytes ws)
  toList b = L.unpackBytes (toLazyByteString b)

charUtf8 :: Char -> Builder
charUtf8 c = BSmall 4 (utf8 (prim'ord c))

stringUtf8 :: String -> Builder
stringUtf8 = foldr (\c rest -> charUtf8 c <> rest) BEmpty

-- A surrogate is written as other characters are.
utf8 :: Int -> [Int]
utf8 n
  | n < 0x80 = [n]
  | n < 0x800 = [0xC0 .|. shiftR n 6, more 0]
  | n < 0x10000 = [0xE0 .|. shiftR n 12, more 6, more 0]
  | otherwise = [0xF0 .|. shiftR n 18, more 12, more 6, more 0]
  where
    more k = 0x80 .|. (shiftR n k .&. 63)

-- A chunk that ends here.
flush :: Builder
flush = byteStringInsert S.empty

ensureFree :: Int -> Builder
ensureFree n = BSmall n []

byteStringThreshold :: Int -> S.ByteString -> Builder
byteStringThreshold = BBytes

byteString, byteStringCopy, byteStringInsert :: S.ByteString -> Builder
byteString b = BBytes (2 * L.smallChunkSize) b
byteStringCopy b = BBytes maxBound b
byteStringInsert b = BBytes (-1) b

toLazyByteString :: Builder -> L.ByteString
toLazyByteString b = fresh L.smallChunkSize (\buf -> write buf L.smallChunkSize 0 b [])

-- What `next` does with a new chunk of `size` bytes.
fresh :: Int -> (S.Bytes -> a) -> a
fresh size next = case prim'runIO (prim'bytesNew size) of buf -> buf `prim'seq` next buf

-- The first `pos` bytes of the chunk, and what follows them. A chunk that is not half full
-- does not keep its bytes.
finish :: S.Bytes -> Int -> Int -> L.ByteString -> L.ByteString
finish buf size pos rest
  | pos == 0 = rest
  | 2 * pos < size = L.Chunk (S.createSlice pos (\d -> S.copyRaw d 0 buf 0 pos)) rest
  | otherwise = L.Chunk (S.slice 0 pos (S.fromHostBytes buf)) rest

-- Ends the chunk, and goes on in one of `needed` bytes or more.
full :: S.Bytes -> Int -> Int -> Int -> (S.Bytes -> Int -> L.ByteString) -> L.ByteString
full buf size pos needed next =
  let size' = max needed L.defaultChunkSize
  in finish buf size pos (fresh size' (\buf' -> next buf' size'))

-- Ends the chunk, unless it is empty, and puts a byte string after it.
insert :: S.Bytes -> Int -> Int -> S.ByteString -> (S.Bytes -> Int -> L.ByteString) -> L.ByteString
insert buf size pos b next
  | pos == 0 = L.chunk b (next buf size)
  | otherwise =
      finish buf size pos
        (L.chunk b (fresh L.defaultChunkSize (\buf' -> next buf' L.defaultChunkSize)))

continue :: S.Bytes -> Int -> Int -> [Builder] -> L.ByteString
continue buf size !pos [] = finish buf size pos L.Empty
continue buf size !pos (b : bs) = write buf size pos b bs

-- Writes the builder and those after it into a chunk of `size` bytes, of which `pos` are
-- written.
write :: S.Bytes -> Int -> Int -> Builder -> [Builder] -> L.ByteString
write buf size !pos b bs = case b of
  BAppend x y -> write buf size pos x (y : bs)
  BEmpty -> continue buf size pos bs
  BByte x -> number 1 (S.pokeBytes buf pos x)
  BWord16BE x -> number 2 (pokeBE buf pos 8 x)
  BWord32BE x -> number 4 (pokeBE buf pos 24 x)
  BWord64BE x -> number 8 (pokeBE buf pos 56 x)
  BSmall bound xs
    | pos + bound > size -> full buf size pos bound (\buf' size' -> small buf' size' 0 xs)
    | otherwise -> small buf size pos xs
  BBytes limit x
    | S.length x <= limit -> copied buf size pos x bs
    | otherwise -> insert buf size pos x (\buf' size' -> continue buf' size' 0 bs)
  BStep step -> steps buf size pos (step (\(BufferRange p _) -> return (Done p ()))) bs
  where
    number n action
      | pos + n > size = full buf size pos n (\buf' size' -> write buf' size' 0 b bs)
      | otherwise = prim'seq (prim'runIO action) (continue buf size (pos + n) bs)
    small buf' size' !at [] = continue buf' size' at bs
    small buf' size' !at (x : xs) = prim'seq (prim'runIO (S.pokeBytes buf' at x)) (small buf' size' (at + 1) xs)

-- The bytes of the number from the one at bit `shift` to the lowest.
pokeBE :: S.Bytes -> Int -> Int -> Int -> IO ()
pokeBE buf !pos !shift x
  | shift < 0 = return ()
  | otherwise = S.pokeBytes buf pos (shiftR x shift) >> pokeBE buf (pos + 1) (shift - 8) x

-- The bytes go on in the next chunk if this one has no room for all of them.
copied :: S.Bytes -> Int -> Int -> S.ByteString -> [Builder] -> L.ByteString
copied buf size pos b bs
  | n <= room = prim'seq (prim'runIO (S.copySlice buf pos b)) (continue buf size (pos + n) bs)
  | otherwise =
      prim'seq (prim'runIO (S.copySlice buf pos (S.slice 0 room b)))
        (full buf size size 1 (\buf' size' -> copied buf' size' 0 (S.slice room (n - room) b) bs))
  where
    n = S.length b
    room = size - pos

steps :: S.Bytes -> Int -> Int -> BuildStep () -> [Builder] -> L.ByteString
steps buf size pos step bs = prim'runIO (prim'arrayNew 0 () >>= \slots ->
  let address (I# i) = Ptr (Addr# (unsafeCoerce# buf) slots i)
      written (Ptr (Addr# _ _ end)) = I# end
  in step (BufferRange (address pos) (address size)) >>= \signal -> return $! case signal of
       Done p _ -> continue buf size (written p) bs
       BufferFull n p next ->
         full buf size (written p) n (\buf' size' -> steps buf' size' 0 next bs)
       InsertChunk p b next ->
         insert buf size (written p) b (\buf' size' -> steps buf' size' 0 next bs))
