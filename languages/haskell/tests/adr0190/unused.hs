module Main where

import Control.Exception

data E = E Int deriving (Show)
instance Exception E

data R = R { x :: Int, y :: Int }

shown :: Show a => IO a -> IO ()
shown io = do
  r <- try io
  putStrLn (either (\e -> "exception " ++ show (e :: E)) show r)

main :: IO ()
main = do
  print (length [throw (E 1), 2 :: Int])
  shown (fmap (const 'r') (return (throw (E 1)) :: IO Int))
  shown (fmap length (evaluate [throw (E 1) :: Int]))
  shown ((throwIO (E 1) :: IO ()) `seq` return ())
  shown ((fail "f" :: IO ()) `seq` return ())
  shown ((throw (E 1) :: IO ()) `seq` return ())
  shown (evaluate (fst (1 :: Int, error "e" :: Int)))
  r <- evaluate (R { x = 1 })
  print (x r)
  print (const 1 (y r) :: Int, const 2 (div 1 (0 :: Int)) :: Int)
  shown (evaluate (length (takeWhile (< 3) [1, 2, 3, throw (E 2)])))
