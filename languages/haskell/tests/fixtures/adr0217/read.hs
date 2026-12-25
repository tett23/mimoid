module Main where
import Data.Complex
import Data.Functor.Classes (readsPrec1)

one :: String -> IO ()
one s = print (reads s :: [(Complex Int, String)])

main :: IO ()
main = do
  print (read " ( 1 :+ 2 )" :: Complex Int)
  mapM_ one ["1 :+ 2", "1:+2 x", "(-1) :+ (-2)", "-1 :+ 2", "1 :+ 2 :+ 3", "1 + 2", "((1) :+ 2)"]
  print (readsPrec 6 "1 :+ 2" :: [(Complex Int, String)], readsPrec 7 "1 :+ 2" :: [(Complex Int, String)])
  print (read "[1.5 :+ (-2), 0 :+ 1e3]" :: [Complex Double])
  print (read "Just ((1 :+ 2) :+ (3 :+ 4))" :: Maybe (Complex (Complex Int)))
  print (readsPrec1 0 "'a' :+ 'b' c" :: [(Complex Char, String)])
