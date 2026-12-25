import Control.Monad.ST
import Data.STRef
import Data.IORef
import System.IO.Unsafe
sumST :: Int -> Int
sumST n = runST (do { r <- newSTRef 0; modifySTRef r (+ foldr (+) 0 [1 .. n]); readSTRef r })
nested :: Int -> Int
nested 0 = 0
nested n = 1 + runST (do { r <- newSTRef (nested (n - 1)); readSTRef r })
up :: Int -> Int
up 0 = 0
up n = 1 + unsafePerformIO (do { r <- newIORef (up (n - 1)); readIORef r })
main :: IO ()
main = do
  print (sumST 100000)
  print (nested 30000)
  print (up 30000)
  r <- newIORef (0 :: Int)
  mapM_ (\i -> modifyIORef r (+ i)) [1 .. 100000]
  readIORef r >>= print
