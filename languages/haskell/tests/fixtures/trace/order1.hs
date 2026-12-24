module Main where
import Debug.Trace
import Control.Exception
import System.IO

f :: Int -> Int
f n = trace ("f " ++ show n) (n * 2)

g :: Int -> Int -> Int
g a b = a

top :: Int
top = trace "top" 5

fact :: Int -> Int
fact 0 = trace "zero" 1
fact n = trace ("fact " ++ show n) (n * fact (n - 1))

m :: Maybe Int
m = do { traceM "in maybe"; Just 3 }

main :: IO ()
main = do
  let x = f 1
  hPutStrLn stderr "- shared"
  print (x + x)
  hPutStrLn stderr "- same call twice"
  print (f 2 + f 2)
  hPutStrLn stderr "- unused"
  print (g 1 (f 3))
  hPutStrLn stderr "- top level"
  print (top + top)
  print top
  hPutStrLn stderr "- result"
  print (fact 3)
  hPutStrLn stderr "- in IO"
  traceM "one"
  traceM "one"
  hPutStrLn stderr "- in Maybe"
  print m
  hPutStrLn stderr "- nested"
  print (trace (trace "inner" "outer") (trace "value" (7 :: Int)))
  hPutStrLn stderr "- lazy value"
  r0 <- return (trace "never" (8 :: Int))
  hPutStrLn stderr "- message fails"
  r <- try (evaluate (trace ("ab" ++ error "boom") (1 :: Int))) :: IO (Either ErrorCall Int)
  print (either (const "failed") show r)
  hPutStrLn stderr "- value fails"
  r2 <- try (evaluate (trace "before" (error "boom" :: Int))) :: IO (Either ErrorCall Int)
  print (either (const "failed") show r2)
  hPutStrLn stderr "- text"
  print (trace "\12354\233" (1 :: Int))
  print (trace "a\nb" (1 :: Int))
  print (trace "" (1 :: Int))
  hPutStrLn stderr "- list"
  print (sum (map (\k -> traceShow k k) [1, 2, 3 :: Int]))
  mapM_ (\k -> traceM (show k)) [1, 2 :: Int]
  print (traceShowId (Just 'x'))
