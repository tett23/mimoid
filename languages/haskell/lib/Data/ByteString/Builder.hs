-- Builders of byte strings (ADR 0049, ADR 0101): a chunk tree of bytes.
-- The `word` functions write their number big-endian.
module Data.ByteString.Builder
  ( Builder
  , BufferRange (..)
  , BuildSignal (..)
  , builder
  , bufferFull
  , byteString
  , word8
  , word16BE
  , word32BE
  , word64BE
  , toLazyByteString
  , hPutBuilder
  ) where

import Data.Bits (shiftR)
import qualified Data.ByteString as B
import qualified Data.ByteString.Internal as S
import qualified Data.ByteString.Lazy as L
import Data.Word (Word8, Word16, Word32, Word64)
import Foreign.Marshal.Alloc (allocaBytes)
import Foreign.Ptr (Ptr, minusPtr, plusPtr)
import System.IO (Handle)

prim'seq :: a -> b -> b
prim'runIO :: IO a -> a
prim'bytesNew :: Int -> IO S.ByteString
prim'word8ToInt :: Word8 -> Int
prim'word16ToInt :: Word16 -> Int
prim'word32ToInt :: Word32 -> Int
prim'word64ToInt :: Word64 -> Int

data BufferRange = BufferRange (Ptr Word8) (Ptr Word8)

data BuildSignal
  = Done (Ptr Word8)
  | BufferFull Int (Ptr Word8) (BufferRange -> IO BuildSignal)

-- A number is kept as the 64 bits of an Int.
data Builder
  = BEmpty
  | BByte Int
  | BWord16BE Int
  | BWord32BE Int
  | BWord64BE Int
  | BBytes S.ByteString
  | BAppend Builder Builder
  | BStep ((BufferRange -> IO BuildSignal) -> BufferRange -> IO BuildSignal)

builder :: ((BufferRange -> IO BuildSignal) -> BufferRange -> IO BuildSignal) -> Builder
builder = BStep

bufferFull :: Int -> Ptr Word8 -> (BufferRange -> IO BuildSignal) -> BuildSignal
bufferFull = BufferFull

hPutBuilder :: Handle -> Builder -> IO ()
hPutBuilder h b = B.hPut h (L.toStrict (toLazyByteString b))

instance Semigroup Builder where
  BEmpty <> b = b
  a <> b = BAppend a b

instance Monoid Builder where
  mempty = BEmpty

byteString :: S.ByteString -> Builder
byteString b = if S.length b == 0 then BEmpty else BBytes b

word8 :: Word8 -> Builder
word8 w = BByte (prim'word8ToInt w)

word16BE :: Word16 -> Builder
word16BE w = BWord16BE (prim'word16ToInt w)

word32BE :: Word32 -> Builder
word32BE w = BWord32BE (prim'word32ToInt w)

word64BE :: Word64 -> Builder
word64BE w = BWord64BE (prim'word64ToInt w)

growCap :: Int -> Int -> Int
growCap cap needed =
  if cap >= needed
    then cap
    else growCap (cap * 2) needed

ensure :: S.ByteString -> Int -> Int -> Int -> IO (S.ByteString, Int)
ensure buf cap pos needed =
  if pos + needed <= cap
    then return (buf, cap)
    else
      let newCap = growCap (if cap <= 0 then 64 else cap * 2) (pos + needed)
      in prim'bytesNew newCap >>= \newBuf ->
           S.copyBytes newBuf 0 buf 0 pos >> return (newBuf, newCap)

writeW16BE :: S.ByteString -> Int -> Int -> IO ()
writeW16BE buf off w =
  S.pokeByte buf off (shiftR w 8) >> S.pokeByte buf (off + 1) w

writeW32BE :: S.ByteString -> Int -> Int -> IO ()
writeW32BE buf off w =
  S.pokeByte buf off (shiftR w 24)
    >> S.pokeByte buf (off + 1) (shiftR w 16)
    >> S.pokeByte buf (off + 2) (shiftR w 8)
    >> S.pokeByte buf (off + 3) w

writeW64BE :: S.ByteString -> Int -> Int -> IO ()
writeW64BE buf off w =
  S.pokeByte buf off (shiftR w 56)
    >> S.pokeByte buf (off + 1) (shiftR w 48)
    >> S.pokeByte buf (off + 2) (shiftR w 40)
    >> S.pokeByte buf (off + 3) (shiftR w 32)
    >> S.pokeByte buf (off + 4) (shiftR w 24)
    >> S.pokeByte buf (off + 5) (shiftR w 16)
    >> S.pokeByte buf (off + 6) (shiftR w 8)
    >> S.pokeByte buf (off + 7) w

nextChunk :: S.ByteString -> Int -> Int -> [Builder] -> IO S.ByteString
nextChunk buf cap pos [] =
  if pos == cap
    then return buf
    else
      prim'bytesNew pos >>= \out ->
        S.copyBytes out 0 buf 0 pos >> return out
nextChunk buf cap pos (x : xs) = go buf cap pos x xs

go :: S.ByteString -> Int -> Int -> Builder -> [Builder] -> IO S.ByteString
go buf cap pos cur stack = case cur of
  BEmpty -> nextChunk buf cap pos stack
  BByte x ->
    case prim'runIO (ensure buf cap pos 1) of
      (b, c) ->
        let pos' = pos + 1
        in prim'seq pos' (prim'seq (prim'runIO (S.pokeByte b pos x)) (nextChunk b c pos' stack))
  BWord16BE w ->
    case prim'runIO (ensure buf cap pos 2) of
      (b, c) ->
        let pos' = pos + 2
        in prim'seq pos' (prim'seq (prim'runIO (writeW16BE b pos w)) (nextChunk b c pos' stack))
  BWord32BE w ->
    case prim'runIO (ensure buf cap pos 4) of
      (b, c) ->
        let pos' = pos + 4
        in prim'seq pos' (prim'seq (prim'runIO (writeW32BE b pos w)) (nextChunk b c pos' stack))
  BWord64BE w ->
    case prim'runIO (ensure buf cap pos 8) of
      (b, c) ->
        let pos' = pos + 8
        in prim'seq pos' (prim'seq (prim'runIO (writeW64BE b pos w)) (nextChunk b c pos' stack))
  BBytes bs ->
    let n = S.length bs
    in if n <= 0
         then nextChunk buf cap pos stack
         else case prim'runIO (ensure buf cap pos n) of
                (b, c) ->
                  let pos' = pos + n
                  in prim'seq pos' (prim'seq (prim'runIO (S.copyBytes b pos bs 0 n)) (nextChunk b c pos' stack))
  BAppend x y -> case x of
    BEmpty -> go buf cap pos y stack
    BByte w ->
      case prim'runIO (ensure buf cap pos 1) of
        (b, c) ->
          let pos' = pos + 1
          in prim'seq pos' (prim'seq (prim'runIO (S.pokeByte b pos w)) (go b c pos' y stack))
    BWord16BE w ->
      case prim'runIO (ensure buf cap pos 2) of
        (b, c) ->
          let pos' = pos + 2
          in prim'seq pos' (prim'seq (prim'runIO (writeW16BE b pos w)) (go b c pos' y stack))
    BWord32BE w ->
      case prim'runIO (ensure buf cap pos 4) of
        (b, c) ->
          let pos' = pos + 4
          in prim'seq pos' (prim'seq (prim'runIO (writeW32BE b pos w)) (go b c pos' y stack))
    BWord64BE w ->
      case prim'runIO (ensure buf cap pos 8) of
        (b, c) ->
          let pos' = pos + 8
          in prim'seq pos' (prim'seq (prim'runIO (writeW64BE b pos w)) (go b c pos' y stack))
    BBytes bs ->
      let n = S.length bs
      in if n <= 0
           then go buf cap pos y stack
           else case prim'runIO (ensure buf cap pos n) of
                  (b, c) ->
                    let pos' = pos + n
                    in prim'seq pos' (prim'seq (prim'runIO (S.copyBytes b pos bs 0 n)) (go b c pos' y stack))
    BAppend _ _ -> go buf cap pos x (y : stack)
  BStep mkStep ->
    let bs = runStep mkStep
        n = S.length bs
     in if n <= 0
          then nextChunk buf cap pos stack
          else case prim'runIO (ensure buf cap pos n) of
                 (b, c) ->
                   let pos' = pos + n
                    in prim'seq pos' (prim'seq (prim'runIO (S.copyBytes b pos bs 0 n)) (nextChunk b c pos' stack))

runStep :: ((BufferRange -> IO BuildSignal) -> BufferRange -> IO BuildSignal) -> S.ByteString
runStep mkStep = prim'runIO (tryStep 256)
  where
    tryStep cap =
      allocaBytes cap $ \p -> do
        let ope = p `plusPtr` cap
        sig <- mkStep (\(BufferRange op _) -> return (Done op)) (BufferRange p ope)
        case sig of
          Done op -> do
            let n = op `minusPtr` p
            return (S.unsafeCreate n (\dst -> do
              let copyLoop i =
                    if i >= n
                      then return ()
                      else do
                        -- fallback via step bytes
                        return ()
              copyLoop 0))
          BufferFull needed _ _ -> tryStep (max (cap * 2) needed)

toLazyByteString :: Builder -> L.ByteString
toLazyByteString b = case b of
  BEmpty -> L.fromStrict (S.unsafeCreate 0 (\_ -> return ()))
  BBytes bs -> L.fromStrict bs
  _ -> L.fromStrict (prim'runIO (prim'bytesNew 256 >>= \buf -> go buf 256 0 b []))
