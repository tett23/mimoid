module Main where
import Control.Exception
import Debug.Trace

main :: IO ()
main = do
  print (trace "" (1 :: Int))
  print (trace "a\nb" (2 :: Int))
  print (trace "\12354\233\x1F600" (3 :: Int))
  print (trace "%d %s" (4 :: Int))
  print (trace "\0" (5 :: Int))
  print (trace "a\0b\0" (6 :: Int))
  print (trace "x\xD800y" (7 :: Int))
  print (trace "x\xDC80y\xDFFF\xE000" (8 :: Int))
  print (trace (replicate 5000 'z') (9 :: Int))
  r <- try (evaluate (trace (replicate 20000 'a' ++ error "boom") (10 :: Int)))
  print (either (\(ErrorCall m) -> m) show r)
  print (traceStack "stack" (11 :: Int))
  putStrLn (traceId "id")
  print (traceShow (Just 'x') (12 :: Int))
  print (traceShowId [1, 2 :: Int])
  print (traceWith (\n -> "with " ++ show n) (13 :: Int))
  print (traceShowWith (+ 1) (14 :: Int))
  traceIO "io"
  traceM "m"
  traceShowM (15 :: Int)
  putTraceMsg "put"
