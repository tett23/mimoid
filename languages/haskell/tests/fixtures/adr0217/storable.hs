module Main where
import Data.Complex
import Foreign (alloca)
import Foreign.Storable

main :: IO ()
main = do
  print (sizeOf (0 :: Complex Double), alignment (0 :: Complex Double), sizeOf (0 :: Complex Float))
  alloca $ \p -> do
    poke p (1.5 :+ (-2.5) :: Complex Double)
    z <- peek p
    x <- peekByteOff p 8 :: IO Double
    print (z, x)
