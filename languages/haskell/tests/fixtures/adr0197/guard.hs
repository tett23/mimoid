module Main where
import Control.Applicative (Alternative (..), ZipList (..))
import Control.Monad

g :: Alternative f => Bool -> f ()
g = guard

pythagorean :: Int -> [(Int, Int, Int)]
pythagorean n = do
  a <- [1 .. n]
  b <- [a .. n]
  c <- [b .. n]
  guard (a * a + b * b == c * c)
  return (a, b, c)

safeDiv :: Int -> Int -> Maybe Int
safeDiv a b = guard (b /= 0) >> Just (a `div` b)

main :: IO ()
main = do
  print (pythagorean 20)
  print (safeDiv 7 2, safeDiv 7 0)
  print (g True :: Maybe (), g False :: Maybe ())
  print (g True :: [()], g False :: [()])
  print (getZipList (guard False *> ZipList [1 :: Int, 2]))
  print (take 3 [x | x <- [1 :: Int ..], () <- guard (odd x)])
  print (guard False *> (undefined :: Maybe Int))
