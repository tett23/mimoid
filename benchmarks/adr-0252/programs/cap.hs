import Data.List (foldl')
{-# NOINLINE report #-}
report :: String -> [Int] -> IO ()
report s xs = putStrLn (s ++ show (foldl' (+) 0 xs))
{-# NOINLINE size #-}
size :: Int -> Int
size k = k + 100000
main :: IO ()
main = report "s=" (take (size 0) [0 ..])
