{-# LANGUAGE LambdaCase #-}
{-# LANGUAGE MultiWayIf #-}
{-# LANGUAGE BangPatterns #-}
module Main where

import Control.Exception
import Data.Bits
import Data.Typeable
import Numeric.Natural
import System.IO.Error

data R = A { x :: Int, y :: Int } | B { z :: Int } deriving (Show)
class C a where
  m :: a -> Int
  (<+>) :: a -> Int
instance C Int

-- The type and the message without the place, which GHC writes in front of a message or after `at`.
t :: String -> a -> IO ()
t name v = report name (evaluate v >> return ())

report :: String -> IO () -> IO ()
report name io = do
  r <- try io
  putStrLn (name ++ ": " ++ either (\(SomeException e) -> show (typeOf e) ++ " " ++ show (noPlace (show e))) (const "ok") r)

noPlace :: String -> String
noPlace s
  | take 34 s == "user error (Pattern match failure " = upTo "" s
  | take 11 s == "failures.hs" = drop 1 (dropWhile (/= ' ') s)
  | otherwise = s
  where
    upTo _ "" = s
    upTo before r
      | take 4 r == " at " = reverse before ++ ")"
      | otherwise = upTo (take 1 r ++ before) (drop 1 r)

f :: Int -> Int
f 0 = 1
g :: Int -> Int
g a | a > 5 = 1
(<+++>) :: Int -> Int -> Int
0 <+++> 0 = 1

none :: Maybe Int
none = Nothing

main :: IO ()
main = do
  let n = 1 :: Int
  t "function" (f n)
  t "guard" (g n)
  t "operator" (n <+++> n)
  t "case" (case n of { 0 -> 'a' })
  t "case guard" (case n of { k | k > 5 -> 'a' })
  t "lambda" ((\(Just q) -> q) none)
  t "\\case" ((\case { 0 -> 'a' }) n)
  t "\\cases" ((\cases { 0 1 -> 'a' }) n n)
  t "multi-way if" (if | n > 5 -> 'a')
  t "selector" (x (B 1))
  t "update" ((B 1) { x = 2 })
  t "field" (y (A { x = 1 }))
  t "method" (m n)
  t "binding" (let (Just q) = none in q)
  t "tuple binding" (let (q, Just w) = (1 :: Int, none) in w)
  t "list binding" (let q : (w : r) = [n] in w)
  t "variable guard" (let q | n > 5 = 'a' in q)
  t "binding guard" (let (q, w) | n > 5 = ('a', 'b') in w)
  t "strict binding" (let !(Just q) = none in q)
  t "lazy" ((\ ~(Just q) -> q) none)
  t "local" (let h 0 = 1 in h n :: Int)
  t "undefined" (undefined :: Int)
  t "error" (error "e" :: Int)
  t "div" (div n 0)
  t "overflow" (div minBound (-1 :: Int))
  t "shift" (shiftL n (-1))
  t "Integer" (mod (2 :: Integer) 0)
  t "Natural" (1 - 2 :: Natural)
  report "fail" (fail "f")
  report "do" (do { Just q <- return none; print q })
  report "userError" (ioError (userError "u"))
  report "empty userError" (ioError (userError ""))
  report "mkIOError" (ioError (mkIOError doesNotExistErrorType "loc" Nothing (Just "p")))
  report "exists" (ioError (mkIOError alreadyExistsErrorType "" Nothing Nothing))
  r <- try (try (evaluate (div 1 (0 :: Int)))) :: IO (Either SomeException (Either ErrorCall Int))
  print r
  e <- tryIOError (ioError (userError "q"))
  print (either isUserError (const False) e, either isDoesNotExistError (const False) e, isAlreadyExistsError (mkIOError alreadyExistsErrorType "" Nothing Nothing))
  catchIOError (ioError (userError "c")) print
  print [Overflow, Underflow, LossOfPrecision, DivideByZero, Denormal, RatioZeroDenominator]
  print [StackOverflow, HeapOverflow, ThreadKilled, UserInterrupt]
