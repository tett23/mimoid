{-# LANGUAGE ScopedTypeVariables #-}
-- What the operations do, one after another in one thread.
import Control.Applicative
import Control.Concurrent
import Control.Concurrent.STM
import Control.Exception
import Control.Monad
import Control.Monad.Fix
import System.IO.Unsafe (unsafePerformIO)

look :: Show a => String -> TVar a -> IO ()
look name v = readTVarIO v >>= \x -> putStrLn (name ++ " " ++ show x)

outcome :: Show a => String -> IO a -> IO ()
outcome name io = do
  r <- try io
  putStrLn (name ++ " " ++ either (\(e :: SomeException) -> "threw " ++ head (lines (displayException e))) show r)

main :: IO ()
main = do
  a <- newTVarIO (0 :: Int)
  b <- newTVarIO (0 :: Int)
  outcome "orElse" (atomically ((writeTVar a 1 >> retry) `orElse` readTVar a))
  look "a" a
  outcome "throwSTM" (atomically (writeTVar a 2 >> throwSTM (ErrorCall "out") :: STM ()))
  look "a" a
  outcome "catchSTM" (atomically (catchSTM (writeTVar a 3 >> throwSTM (ErrorCall "in"))
    (\(ErrorCall m) -> readTVar a >>= \x -> writeTVar b (x + 10) >> return () <* check (m == "in"))))
  look "a" a
  look "b" b
  outcome "other handler" (atomically (catchSTM (throwSTM (ErrorCall "not mine")) (\(_ :: ArithException) -> return ())))
  outcome "left throws" (atomically (throwSTM (ErrorCall "left") `orElse` return ()))
  outcome "retry in catchSTM" (atomically (catchSTM retry (\(e :: SomeException) -> return ("handler " ++ show e)) `orElse` return "right"))
  outcome "retry alone" (atomically retry :: IO ())
  outcome "check" (atomically (readTVar a >>= check . (> 0)))
  outcome "both retry" (atomically (retry <|> mzero) :: IO ())
  outcome "nested" (atomically (return $! unsafePerformIO (atomically (readTVar a))))
  outcome "after nested" (atomically (writeTVar a 5 >> readTVar a))
  outcome "own write" (atomically (writeTVar a 6 >> modifyTVar a (* 2) >> modifyTVar' a (+ 1) >> readTVar a))
  outcome "swap" (atomically (swapTVar a 1))
  outcome "state" (atomically (stateTVar a (\x -> (show x, x + 1))))
  look "a" a
  -- A value that nothing needs is not evaluated.
  lazy <- newTVarIO (1 :: Int)
  atomically (writeTVar lazy undefined)
  atomically (writeTVar lazy 2)
  look "lazy" lazy
  _ <- atomically (writeTVar lazy undefined >> modifyTVar lazy (const 3) >> return ())
  look "lazy" lazy
  outcome "modifyTVar'" (atomically (writeTVar lazy (error "strict") >> modifyTVar' lazy (+ 1)))
  look "lazy" lazy
  print (a == a, a == b)
  outcome "monoid" (atomically (pure "x" <> pure "y" <> mempty))
  outcome "fix" (fmap (take 5) (atomically (mfix (\xs -> newTVar 1 >>= readTVar >>= \x -> return (x : map (* 2) (xs :: [Int]))))))
  -- Values that are not one word.
  big <- newTVarIO (2 ^ (62 :: Int) :: Int)
  dbl <- newTVarIO (1.5 :: Double)
  huge <- newTVarIO (3 ^ (100 :: Int) :: Integer)
  replicateM_ 3 (atomically (do
    x <- readTVar big
    y <- readTVar dbl
    z <- readTVar huge
    writeTVar big (x + 1)
    writeTVar dbl (y * 2)
    writeTVar huge (z + 1)))
  look "big" big
  look "dbl" dbl
  look "huge" huge
  -- Many writes in one transaction, and many transactions.
  vars <- mapM newTVarIO [1 .. 1000 :: Int]
  atomically (forM_ vars (\v -> modifyTVar' v (* 2)))
  xs <- atomically (mapM readTVar vars)
  print (sum xs)
  forM_ [1 .. 100000 :: Int] (\i -> atomically (modifyTVar' a (+ i) >> modifyTVar' b (subtract i)))
  look "a" a
  look "b" b
