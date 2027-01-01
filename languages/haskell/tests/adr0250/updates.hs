-- I8: the other functions of the library that read a reference and then write it.
module Main where

import Control.Concurrent
import Control.Concurrent.STM
import Control.Exception
import Control.Monad
import Data.IORef
import System.Exit
import System.IO
import System.Process

main :: IO ()
main = do
  references
  transactions
  processes
  handles

-- Starts the actions at the same time.
together :: [IO a] -> IO [Either SomeException a]
together actions = do
  gate <- newEmptyMVar
  ends <- forM actions $ \action -> do
    end <- newEmptyMVar
    _ <- forkIO (readMVar gate >> try action >>= putMVar end)
    return end
  threadDelay 1000
  putMVar gate ()
  mapM takeMVar ends

references :: IO ()
references = do
  r <- newIORef (0 :: Int)
  s <- newIORef (0 :: Int)
  _ <- together (replicate 4 (replicateM_ 200 (do
    atomicModifyIORef' r (\x -> (x + 1, ()))
    atomicModifyIORef s (\x -> (x + 1, ())))))
  readIORef r >>= print
  readIORef s >>= print

transactions :: IO ()
transactions = do
  v <- newTVarIO (0 :: Int)
  q <- newTQueueIO
  results <- together (replicate 6 (forM_ [1 .. 30 :: Int] (\i ->
    atomically (modifyTVar' v (+ 1) >> writeTQueue q i))))
  print [show e | Left e <- results]
  readTVarIO v >>= print
  taken <- together (replicate 6 (replicateM 30 (atomically (readTQueue q))))
  print (sum (map (either (const 0) sum) taken))
  forM_ [1 .. 10 :: Int] $ \_ -> do
    box <- newEmptyTMVarIO
    got <- together ((7 <$ atomically (putTMVar box ())) : [7 <$ atomically (readTMVar box) | _ <- [1 .. 4 :: Int]])
    when (length [() | Right (7 :: Int) <- got] /= 5) (putStrLn "a thread was not woken")

-- Every thread gets the exit code.
processes :: IO ()
processes = forM_ [1 .. 10 :: Int] $ \_ -> do
  p <- spawnProcess "sh" ["-c", "exit 3"]
  codes <- together (replicate 4 (waitForProcess p))
  when (length [() | Right (ExitFailure 3) <- codes] /= 4) (print (map (either show show) codes))

-- One of the threads gets the input, and the number of the handle can be used again.
handles :: IO ()
handles = do
  writeFile "updates.txt" "text"
  forM_ [1 .. 20 :: Int] $ \_ -> do
    h <- openFile "updates.txt" ReadMode
    found <- together (replicate 3 (hGetContents h))
    let texts = [s | Right s <- found]
    when (texts /= ["text"]) (print texts)
    hClose h
  many <- together (replicate 4 (replicateM_ 20 (do
    h <- openFile "updates.txt" ReadMode
    s <- hGetContents h
    when (s /= "text") (putStrLn s)
    hClose h)))
  print [show e | Left e <- many]
  h <- openFile "updates.txt" ReadMode
  hGetLine h >>= putStrLn
  hClose h
