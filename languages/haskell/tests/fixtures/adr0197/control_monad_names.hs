module Main where
import Control.Monad

half :: Int -> Maybe Int
half n = if even n then Just (n `div` 2) else Nothing

say :: Int -> IO Int
say n = print n >> return (n * 2)

main :: IO ()
main = do
  print (join [[1 :: Int], [2, 3]], join (Just (Nothing :: Maybe Int)))
  _ <- join (say <$> say 1)
  print ((half >=> half) 12, (half >=> half) 6)
  print ((show <=< (\x -> [x, x + 1])) (1 :: Int))
  print ((half >=> half >=> half) 8, (half <=< half . (+ 1)) 7)
  print ((+ 1) <$!> Just (1 :: Int))
  print (negate <$!> [1 :: Int, 2] ++ [])
  _ <- say <$!> pure 3 >>= id
  print (maybe "none" (const "some") (const undefined <$> Just ()) :: String)
  print (mapAndUnzipM (\x -> if x > 0 then Just (x, show x) else Nothing) [1 :: Int, 2, 3])
  print (mapAndUnzipM (\x -> if x > 1 then Just (x, show x) else Nothing) [1 :: Int, 2, 3])
  (as, bs) <- mapAndUnzipM (\x -> print x >> return (x, x * x)) [4 :: Int, 5]
  print (as, bs)
  print (mfilter even (Just (2 :: Int)), mfilter even (Just (3 :: Int)), mfilter odd [1 :: Int .. 5])
  print (liftM2 (,) [1 :: Int, 2] "ab")
  print (liftM3 (,,) (Just 'a') (Just 'b') (Just (1 :: Int)))
  print (liftM4 (\a b c d -> [a, b, c, d]) (Just 'a') (Just 'b') (Just 'c') (Just 'd'))
  print =<< liftM5 (\a b c d e -> a + b * c - d * e) (say 1) (say 2) (say 3) (say 4) (say 5)
