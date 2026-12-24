{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.ByteString as B
import qualified Data.ByteString.Char8 as C
import qualified Data.ByteString.Internal as BI
import qualified Data.ByteString.Unsafe as U
import qualified Data.Text as T
import qualified Data.Text.Encoding as TE
import Foreign.Marshal.Alloc (mallocBytes)
import Foreign.Ptr (Ptr, castPtr, plusPtr)
import Foreign.Storable (pokeByteOff)
import Data.Word (Word8)
import System.IO (stdout)

b :: B.ByteString
b = C.pack "abcdefgh"

mid :: B.ByteString
mid = B.take 4 (B.drop 2 b)

filled :: Int -> IO (Ptr Word8)
filled n = do
  p <- mallocBytes n
  mapM_ (\i -> pokeByteOff p i (fromIntegral (65 + i) :: Word8)) [0 .. n - 1]
  return p

rebuild :: B.ByteString -> Int -> B.ByteString
rebuild (BI.BS p _) n = BI.BS p n

sizeOf' :: B.ByteString -> Int
sizeOf' (BI.BS _ n) = n

main :: IO ()
main = do
  print [B.take (-1) b, B.take 100 b, B.drop (-1) b, B.drop 100 b, B.drop 8 b]
  print [B.take 1 B.empty, B.drop 1 B.empty, B.take 0 mid, B.drop 4 mid]
  print (mid, B.length mid, B.unpack mid)
  print (B.splitAt 1 mid, B.splitAt 9 mid)
  print (B.drop 1 mid, B.take 1 (B.drop 1 mid))
  print (B.tail mid, B.null (B.drop 4 mid))
  print (mid == C.pack "cdef", compare mid (C.pack "cdeg"))
  print (mid < b, mid == B.drop 2 b)
  print (B.isPrefixOf (B.drop 2 b) b, B.isPrefixOf (B.take 2 mid) mid, B.stripPrefix "cd" mid)
  print (B.breakSubstring "ef" mid, B.breakSubstring "x" mid, B.breakSubstring "" mid)
  print (mid <> mid, mid <> B.empty, B.copy mid)
  print (C.break (== 'e') mid, C.span (< 'e') mid)
  print (C.split 'd' mid, C.cons 'x' mid, C.snoc mid 'y')
  print (C.lines (B.drop 1 "a\nbc\n\nd"), C.words (B.drop 1 "a b  c "))
  print (C.any (== 'h') mid, C.all (> 'b') mid)
  print (U.unsafeIndex mid 1, U.unsafeHead mid, U.unsafeTail mid)
  print (U.unsafeTake 2 mid, U.unsafeDrop 2 mid)
  B.hPut stdout mid
  B.hPut stdout (B.take 2 b)
  B.hPut stdout (B.drop 8 b)
  putStrLn ""
  U.unsafeUseAsCStringLen mid (\(p, n) -> B.hPut stdout =<< U.unsafePackCStringLen (p, n))
  U.unsafeUseAsCStringLen mid (\(p, _) -> B.hPut stdout =<< U.unsafePackCStringLen (p `plusPtr` 1, 2))
  putStrLn ""
  print (sizeOf' mid, rebuild mid 3)
  print (rebuild mid 0, rebuild (B.drop 1 mid) 2)
  p <- filled 5
  whole <- U.unsafePackMallocCStringLen (castPtr p, 5)
  print (whole, B.length whole, B.drop 3 whole)
  q <- filled 5
  part <- U.unsafePackMallocCStringLen (castPtr q, 3)
  print (part, B.length part, B.drop 1 part)
  let s = TE.encodeUtf8 (T.pack "xyz\233\26085z")
      t = TE.decodeUtf8' (B.drop 3 s)
  print (B.unpack s, t)
  print (fmap T.length t, fmap T.unpack t)
  print (TE.decodeUtf8' (B.drop 4 s), TE.decodeUtf8' (B.take 4 s))
  print (B.unpack (TE.encodeUtf8 (T.drop 1 (T.pack "\233ab"))), TE.encodeUtf8 (T.take 0 "ab"))
