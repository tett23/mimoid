module Main where

import Control.Exception

data P = P Int Int Int deriving (Eq, Ord)

data T = A | B Int | C Int Int deriving (Eq, Ord)

attempt :: Bool -> IO ()
attempt b = do
  r <- try (evaluate b) :: IO (Either ErrorCall Bool)
  putStrLn (either (const "error") show r)

main :: IO ()
main = do
  attempt (P 1 (error "a") 1 < P 2 (error "b") 2)
  attempt (P 1 1 (error "a") < P 1 2 (error "b"))
  attempt (P 1 1 1 >= P 1 1 (error "b"))
  attempt (P (error "a") 1 1 < P 1 1 1)
  attempt (A < B (error "x"))
  attempt (B (error "x") < C 1 1)
  attempt (B (error "x") <= A)
  attempt (C 1 (error "x") > C 2 (error "y"))
  attempt ((1 :: Int, error "x" :: Int) < (2, error "y"))
