module Main where
import Control.Exception
-- throws and catches in a loop, and handles failures as values
check :: Int -> Int
check n = if n `mod` 7 == 3 then throw (ErrorCall ("bad " ++ show n)) else if n `mod` 11 == 5 then error "eleven" else n * 2
one :: Int -> IO Int
one n = evaluate (check n) `catch` \(ErrorCall m) -> return (length m)
loop :: Int -> Int -> IO Int
loop 0 s = return s
loop n s = do
  v <- one n
  w <- try (evaluate (sum (map check [n, n + 1, n + 2]))) :: IO (Either SomeException Int)
  let t = (s + v + either (const 1) id w) `mod` 1000003
  t `seq` loop (n - 1) t
main :: IO ()
main = loop 20000 0 >>= print
