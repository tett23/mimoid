module Main where
import Debug.Trace
import System.IO
h :: Int -> Int
h n = let a = trace "dup" (n + 1) in if n > 0 then a else 0
k :: Int -> Int -> Int
k n i = trace "inv" (n * 3) + i
loop :: Int -> Int -> Int
loop _ 0 = 0
loop n i = k n i + loop n (i - 1)
unused :: Int -> Int
unused n = let _x = trace "dead" n in n
main :: IO ()
main = do
  print (loop 2 3)
  print (h 0, h 1)
  print (unused 4)
  print (map (trace "partial" (+ 1)) [1, 2 :: Int])
  let t = (trace "l" 1 :: Int, trace "r" 2 :: Int)
  print (fst t)
  print (seq t (snd t) + snd t)
  mapM_ print (takeWhile (< 3) [trace ("e" ++ show i) i | i <- [1 .. 9 :: Int]])
  print (trace "a" (1 :: Int) == 1 && trace "b" True || trace "c" True)
  print (case trace "s" (3 :: Int) of { 3 -> trace "t" 'x'; _ -> 'y' })
  putStrLn (traceShow (Just 1 :: Maybe Int) (trace "tail" "end"))
