module Main where
import Data.IORef
import Control.Monad.ST
import Data.STRef
-- mutable cells without a cycle
cnt :: Int -> Int
cnt n = runST (do { r <- newSTRef 0; go r n; readSTRef r })
  where go r 0 = return ()
        go r k = do { modifySTRef' r (+ k); go r (k - 1) }
loop :: Int -> Int -> Int
loop 0 s = s
loop k s = let { t = s + cnt 20 } in t `seq` loop (k - 1) t
main :: IO ()
main = do
  print (loop 20000 0)
  r <- newIORef [0 :: Int]
  mapM_ (\i -> modifyIORef r (\xs -> i : take 5 xs)) [1 .. 20000]
  readIORef r >>= print . sum
