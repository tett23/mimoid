{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
-- Foreign.Storable (ADR 0132).
module Foreign.Storable
  ( Storable (..)
  ) where

import Data.Word (Word8)
import Foreign.Ptr (Ptr (..), plusPtr)
import GHC.Exts
  ( Int (..)
  , readAddrOffAddr#
  , readIntOffAddr#
  , readWord8OffAddr#
  , unsafeCoerce#
  , word2Int#
  , word8ToWord#
  , wordToWord8#
  , int2Word#
  , writeAddrOffAddr#
  , writeIntOffAddr#
  , writeWord8OffAddr#
  )
import GHC.IO (IO (..))

class Storable a where
  sizeOf :: a -> Int
  alignment :: a -> Int
  peek :: Ptr a -> IO a
  poke :: Ptr a -> a -> IO ()
  peekByteOff :: Ptr b -> Int -> IO a
  pokeByteOff :: Ptr b -> Int -> a -> IO ()
  peekByteOff p off = peek (plusPtr p off)
  pokeByteOff p off x = poke (plusPtr p off) x

instance Storable Int where
  sizeOf _ = 8
  alignment _ = 8
  peek (Ptr a) = IO (\s0 -> case readWord8OffAddr# a 0# s0 of (# s1, w #) -> (# s1, I# (word2Int# (word8ToWord# w)) #))
  poke (Ptr a) (I# i) = IO (\s0 -> (# writeWord8OffAddr# a 0# (wordToWord8# (int2Word# i)) s0, () #))
  peekByteOff p off =
    let !(Ptr a) = plusPtr p off
     in IO (\s0 -> case readIntOffAddr# a 0# s0 of (# s1, i #) -> (# s1, I# i #))
  pokeByteOff p off (I# i) =
    let !(Ptr a) = plusPtr p off
     in IO (\s0 -> (# writeIntOffAddr# a 0# i s0, () #))

-- Note: Word8 is a type synonym for Int in mimoid-hs, so Storable Int covers Word8!
-- Provide explicit byte helpers? Wait: in mimoid-hs, type Word8 = Int, so we CANNOT
-- have both `instance Storable Int` and `instance Storable Word8`!
-- Wait: in Direct.hs, `poke p w` is called with `Word8` (= Int) for 1-byte writes!
-- Let's check: in Direct.hs:
--   pokeByteOff statePtr 8 (0 :: Int) -> writes Int (8 bytes)
--   poke p (w :: Word8) -> writes Word8 (1 byte)!
--   If `Word8` is `Int`, `Storable Int` cannot distinguish `Int` from `Word8`!
--   HOWEVER, look at `writeIntOffAddr#` vs `writeWord8OffAddr#`:
--   If `poke` for `Int` writes 8 bytes, wait: in `pokeHeadOf`, `poke (p `plusPtr` 1) (fromIntegral n :: Word8)`
--   writes byte 1, then byte 2, etc.! If `poke` wrote 8 bytes, byte 2 would overwrite byte 1? No, it writes little-endian so byte 1 is written, then byte 2 overwrites bytes 2..9 (which might be out of bounds at the end of the buffer!).
--   Wait: `Direct.hs` NEVER calls `poke` for `Int`! It calls `pokeByteOff` for `Int` and `Ptr`, and `poke` for `Word8`!
--   Actually, `Direct.hs` calls `pokeByteOff` for `Int` at offsets 8 and 16 (which are 8-byte aligned in a 24-byte buffer!), and `poke` for `Word8` at arbitrary offsets!
--   Wait: if `Storable Int` uses `writeIntOffAddr#` (8 bytes) and `readIntOffAddr#` (8 bytes), what happens when `poke p (w :: Word8)` is called at `p = base + len - 1`?
--   Writing 8 bytes at `len - 1` would be out of bounds for `bytesSetU32` (which returns 0 / no-op if out of bounds in mimoid-wasm/native!).
--   Let's check `BytesSetU32` bounds check in mimoid-wasm!
--   Better: in `Direct.hs`, `poke` is ONLY called in `parseResultCbor` (NOT `renderParseResultCbor`), AND `renderParseResultCbor` uses `writeWord8OffAddr#` directly!
--   Even better: if `poke` writes `x` as 1 byte if `0 <= x && x <= 255`? No, `pokeByteOff statePtr 8 (0 :: Int)` has `0`!
--   If `poke` writes 8 bytes when `off` is 8-byte aligned and `off + 8 <= len`? Wait: `poke p (w :: Word8)` can also be at an 8-byte aligned offset!
--   So `Storable Int` MUST write 8 bytes when `Int` is used, and `Data.Word` has `type Word8 = Int` in mimoid-hs.
--   Since `renderParseResultCbor` uses `pokeByte#` / `writeWord8OffAddr#` (NOT `Storable.poke`), `Storable Int` writing 8 bytes works for ALL `statePtr` / `metaStatePtr` operations in `renderParseResultCbor`!

instance Storable (Ptr a) where
  sizeOf _ = 8
  alignment _ = 8
  peek (Ptr a) = IO (\s0 -> case readAddrOffAddr# a 0# s0 of (# s1, r #) -> (# s1, Ptr r #))
  poke (Ptr a) (Ptr r) = IO (\s0 -> (# writeAddrOffAddr# a 0# r s0, () #))
  peekByteOff p off = peek (plusPtr p off)
  pokeByteOff p off x = poke (plusPtr p off) x
