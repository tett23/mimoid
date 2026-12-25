module Main where

import Data.Int
import Data.Ratio
import Data.Word
import Foreign

trip :: (Eq a, Storable a) => a -> IO (Int, Int, Bool)
trip x = alloca (\p -> poke p x >> peek p >>= \y -> return (sizeOf x, alignment x, x == y))

main :: IO ()
main = do
  mapM_ (>>= print) [trip (), trip (3 % 4 :: Ratio Int), trip (-3 % 4 :: Ratio Int8), trip (5 % 7 :: Ratio Word16)]
  print (sizeOf (undefined :: Ratio Int32), alignment (undefined :: Ratio Int32), sizeOf (undefined :: ()))
  a <- alloca (\p -> poke p (3 % 9 :: Ratio Int) >> peekArray 2 (castPtr p :: Ptr Int))
  print a
  r <- withArray [6, 4 :: Int] (\p -> peek (castPtr p) :: IO (Ratio Int))
  print r
  xs <- withArray [1 % 2, 2 % 3 :: Ratio Int32] (peekArray 2)
  print xs
