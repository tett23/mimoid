module Main where
import Control.Exception
import Data.Complex

test :: Complex Int -> IO ()
test z = do
  r <- try (evaluate (z `seq` 'x'))
  case r of
    Left (ErrorCall m) -> putStrLn ("error " ++ m)
    Right c -> print c

main :: IO ()
main = do
  test (1 :+ error "second")
  test (error "first" :+ 2)
  test (1 :+ 2)
