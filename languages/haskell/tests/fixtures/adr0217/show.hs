module Main where
import Data.Complex

main :: IO ()
main = do
  print (2 :+ (-3) :: Complex Int)
  print (Just (1 :+ 2 :: Complex Int))
  print (Just (2 :+ (-3) :: Complex Int))
  print [(-1.5) :+ 0 :: Complex Double]
  print ((1 :+ 2) :+ (3 :+ 4) :: Complex (Complex Int))
  putStrLn (showsPrec 6 (1 :+ 2 :: Complex Int) "" ++ showsPrec 7 (1 :+ 2 :: Complex Int) "")
