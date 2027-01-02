-- I9: an exception that ends a wait for an `MVar` loses no value, and leaves nothing in its queues.
{-# LANGUAGE RankNTypes #-}
module Main where

import Control.Concurrent
import Control.Exception
import Control.Monad
import Data.IORef

rounds :: Int
rounds = 200

main :: IO ()
main = do
  takes <- replicateM rounds (raceTake)
  print (length (filter not takes))
  puts <- replicateM rounds racePut
  print (length (filter not puts))
  reads' <- replicateM rounds raceRead
  print (length (filter not reads'))
  kept <- replicateM rounds raceCancel
  print (length (filter not kept))
  afterwards

-- A thread that fills `end` when `io` ends, even if it is killed before it starts.
start :: MVar () -> ((forall a. IO a -> IO a) -> IO ()) -> IO ThreadId
start end io = mask_ (forkIOWithUnmask (\unmask -> killed (io unmask) >> putMVar end ()))

killed :: IO () -> IO ()
killed io = io `catch` \e -> case e of
  ThreadKilled -> return ()
  _ -> throwIO e

-- The thread that is killed takes the value, or the value is still there.
raceTake :: IO Bool
raceTake = do
  m <- newEmptyMVar
  got <- newIORef 0
  end <- newEmptyMVar
  -- With a mask, the exception comes only while the thread waits, so a value is never on its way.
  t <- start end (\_ -> takeMVar m >>= writeIORef got)
  yield
  both <- newEmptyMVar
  _ <- forkIO (putMVar m 7 >> putMVar both ())
  killThread t
  takeMVar both
  takeMVar end
  x <- readIORef got
  rest <- tryTakeMVar m
  return ((x, rest) `elem` [(7, Nothing), (0, Just 7)])

-- The value of the thread that is killed is there, or it is in no queue.
racePut :: IO Bool
racePut = do
  m <- newMVar 1
  put <- newIORef False
  end <- newEmptyMVar
  t <- start end (\_ -> putMVar m 2 >> writeIORef put True)
  yield
  first <- newEmptyMVar
  _ <- forkIO (takeMVar m >>= putMVar first)
  killThread t
  x <- takeMVar first
  takeMVar end
  wasPut <- readIORef put
  rest <- tryTakeMVar m
  return (x == (1 :: Int) && rest == (if wasPut then Just 2 else Nothing))

-- Without a mask, a thread that was killed gets no value that is put after it ended.
raceRead :: IO Bool
raceRead = do
  m <- newEmptyMVar
  ends <- replicateM 2 newEmptyMVar
  ts <- forM (zip ends [() <$ takeMVar m, () <$ readMVar m]) $ \(end, wait) ->
    start end (\unmask -> unmask wait)
  yield
  mapM_ killThread ts
  mapM_ takeMVar ends
  putMVar m (3 :: Int)
  rest <- tryTakeMVar m
  return (rest == Just 3)

-- A thread whose exception was taken back before it came still waits at its place.
raceCancel :: IO Bool
raceCancel = do
  m <- newEmptyMVar
  got <- newIORef 0
  end <- newEmptyMVar
  t <- start end (\_ -> takeMVar m >>= writeIORef got)
  yield
  sender <- forkIO (killed (killThread t))
  yield
  killThread sender
  putMVar m 3
  takeMVar end
  rest <- tryTakeMVar m
  x <- readIORef got
  return ((x :: Int, rest) `elem` [(3, Nothing), (0, Just 3)])

-- After an exception in a wait, the thread gives the turn again and has its mask back.
afterwards :: IO ()
afterwards = do
  m <- newEmptyMVar
  flag <- newIORef False
  out <- newEmptyMVar
  t <- forkIO $ do
    r <- try (takeMVar m)
    let spin = readIORef flag >>= \set -> if set then return () else spin
    spin
    mask' <- getMaskingState
    putMVar out (either (show :: AsyncException -> String) id r, mask')
  threadDelay 2000
  _ <- forkIO (killThread t >> writeIORef flag True)
  takeMVar out >>= print
