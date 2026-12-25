module Main where

import Data.Int (Int32)
import Data.Word (Word8)
import Foreign.Marshal.Alloc
import Foreign.Marshal.Utils
import Foreign.Ptr (Ptr, plusPtr)
import Foreign.Storable (Storable (..))

bytes :: Ptr Word8 -> Int -> IO [Word8]
bytes p n = mapM (peekElem p) [0 .. n - 1]
  where peekElem q i = peekByteOff q i

-- A program without C: the memory is that of Haskell.
main :: IO ()
main = do
  n <- alloca (\p -> poke p (-7 :: Int32) >> peek p)
  print n
  with (258 :: Int32) (\p -> bytes (p `plusPtr` 0) 4) >>= print
  p <- callocBytes 6
  bytes p 6 >>= print
  fillBytes p 9 2
  poke (p `plusPtr` 2) (1 :: Word8)
  moveBytes (p `plusPtr` 1) p 4
  bytes p 6 >>= print
  moveBytes p (p `plusPtr` 1) 5
  bytes p 6 >>= print
  copyBytes p (p `plusPtr` 4) 2
  bytes p 6 >>= print
  free p
  q <- calloc :: IO (Ptr Int)
  peek q >>= print
  r <- malloc
  poke r 'x'
  new 'y' >>= \s -> copyBytes r s 4 >> free s
  peek r >>= print
  free r
  s <- mallocBytes 2 >>= \s0 -> poke s0 (3 :: Word8) >> reallocBytes s0 100
  peek s >>= print
  t <- realloc s :: IO (Ptr Word8)
  peek t >>= print
  allocaBytesAligned 16 16 (\u -> fillBytes u 5 16 >> bytes u 3) >>= print
  print (fromBool True + fromBool False :: Int, toBool (2 :: Int), toBool (0 :: Int))
  withMany (\x k -> with x k) [1, 2, 3 :: Int] (mapM peek) >>= print
  maybeNew new (Just 'm') >>= peek >>= print
  with (-2.5 :: Double) (\u -> (,) <$> peek u <*> bytes (u `plusPtr` 0) 8) >>= print
  with (0.1 :: Float) (\u -> (,) <$> peek u <*> bytes (u `plusPtr` 0) 4) >>= print
  with True (\u -> (,) <$> peek u <*> bytes (u `plusPtr` 0) 4) >>= print
  with '\x3042' (\u -> (,) <$> peek u <*> bytes (u `plusPtr` 0) 4) >>= print
