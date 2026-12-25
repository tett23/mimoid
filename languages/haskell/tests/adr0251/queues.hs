{-# LANGUAGE FlexibleContexts #-}
-- The values go through the queues in order, and each once.
import Control.Concurrent
import Control.Concurrent.STM
import Control.Concurrent.STM.TArray (TArray)
import Control.Concurrent.STM.TSem
import Control.Monad
import Data.Array.MArray

through :: String -> (Int -> STM ()) -> STM Int -> IO ()
through name put get = do
  _ <- forkIO (forM_ [1 .. 1000] (atomically . put))
  xs <- replicateM 1000 (atomically get)
  putStrLn (name ++ " " ++ show (xs == [1 .. 1000]))

main :: IO ()
main = do
  q <- newTQueueIO
  through "TQueue" (writeTQueue q) (readTQueue q)
  one <- newTBQueueIO 1
  through "TBQueue 1" (writeTBQueue one) (readTBQueue one)
  ten <- atomically (newTBQueue 10)
  through "TBQueue 10" (writeTBQueue ten) (readTBQueue ten)
  m <- newEmptyTMVarIO
  through "TMVar" (putTMVar m) (takeTMVar m)
  c <- newTChanIO
  through "TChan" (writeTChan c) (readTChan c)
  -- What else the queues do.
  atomically (mapM_ (writeTBQueue ten) [1 .. 10])
  atomically ((,,) <$> isFullTBQueue ten <*> lengthTBQueue ten <*> isEmptyTBQueue ten) >>= print
  atomically (flushTBQueue ten) >>= print
  print (capacityTBQueue ten)
  atomically (tryReadTBQueue ten) >>= print
  atomically (writeTQueue q 1 >> writeTQueue q 2 >> unGetTQueue q 0 >> peekTQueue q) >>= print
  atomically (flushTQueue q) >>= print
  atomically (tryPeekTQueue q) >>= print
  bc <- newBroadcastTChanIO
  c1 <- atomically (dupTChan bc)
  atomically (writeTChan bc 'x')
  c2 <- atomically (cloneTChan c1)
  atomically (writeTChan bc 'y')
  atomically (replicateM 2 (readTChan c1)) >>= print
  atomically (replicateM 2 (readTChan c2)) >>= print
  atomically (tryReadTChan c1) >>= print
  t <- newTMVarIO 'a'
  atomically (tryPutTMVar t 'b') >>= print
  atomically (swapTMVar t 'c') >>= print
  atomically (writeTMVar t 'd' >> readTMVar t) >>= print
  atomically ((,) <$> tryTakeTMVar t <*> isEmptyTMVar t) >>= print
  -- A semaphore of two lets two in.
  sem <- atomically (newTSem 2)
  inside <- newTVarIO (0 :: Int)
  most <- newTVarIO (0 :: Int)
  left <- newTVarIO (8 :: Int)
  replicateM_ 8 (forkIO (do
    atomically (waitTSem sem)
    atomically (modifyTVar' inside (+ 1) >> readTVar inside >>= \n -> modifyTVar' most (max n))
    yield
    atomically (modifyTVar' inside (subtract 1) >> signalTSem sem >> modifyTVar' left (subtract 1))))
  atomically (readTVar left >>= check . (== 0))
  readTVarIO most >>= print
  -- An array of variables.
  arr <- atomically (newArray (0, 9) 0) :: IO (TArray Int Int)
  atomically (forM_ [0 .. 9] (\i -> writeArray arr i (i * i)))
  atomically ((writeArray arr 3 100 >> retry) `orElse` writeArray arr 4 200)
  atomically (getElems arr) >>= print
  getBounds arr >>= print
