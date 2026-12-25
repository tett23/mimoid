-- Transactions of more than one thread.
import Control.Concurrent
import Control.Concurrent.STM
import Control.Exception
import Control.Monad

spawn :: IO () -> IO (TMVar ())
spawn io = do
  done <- newEmptyTMVarIO
  _ <- forkFinally io (\_ -> atomically (putTMVar done ()))
  return done

join' :: [TMVar ()] -> IO ()
join' = mapM_ (atomically . takeTMVar)

main :: IO ()
main = do
  -- Ten threads add.
  n <- newTVarIO (0 :: Int)
  ts <- replicateM 10 (spawn (replicateM_ 1000 (atomically (modifyTVar' n (+ 1)) >> yield)))
  join' ts
  readTVarIO n >>= print
  -- The sum of two variables is always 0.
  a <- newTVarIO (0 :: Int)
  b <- newTVarIO (0 :: Int)
  stop <- newTVarIO False
  bad <- newTVarIO (0 :: Int)
  reader <- spawn (let go = do
                         end <- atomically (do
                           x <- readTVar a
                           y <- readTVar b
                           if x + y /= 0 then modifyTVar' bad (+ 1) else return ()
                           readTVar stop)
                         yield
                         if end then return () else go in go)
  movers <- forM [1 .. 4] (\k -> spawn (forM_ [1 .. 10000] (\i -> do
    atomically (modifyTVar' a (+ (k * i)) >> modifyTVar' b (subtract (k * i)))
    if i `mod` 64 == 0 then yield else return ())))
  join' movers
  atomically (writeTVar stop True)
  join' [reader]
  (,,) <$> readTVarIO a <*> readTVarIO b <*> readTVarIO bad >>= print
  -- A hundred threads wait for one write.
  gate <- newTVarIO False
  count <- newTVarIO (0 :: Int)
  waiters <- replicateM 100 (spawn (atomically (readTVar gate >>= check) >> atomically (modifyTVar' count (+ 1))))
  yield
  atomically (writeTVar gate True)
  join' waiters
  readTVarIO count >>= print
  -- Both sides retry, and only what the left one read changes.
  l <- newTVarIO (0 :: Int)
  r <- newTVarIO (0 :: Int)
  got <- newEmptyMVar
  _ <- forkIO (atomically ((readTVar l >>= \x -> check (x > 0) >> return ("left", x))
                 `orElse` (readTVar r >>= \x -> check (x > 0) >> return ("right", x))) >>= putMVar got)
  yield
  atomically (writeTVar l 7)
  takeMVar got >>= print
  -- Two writes wake a thread that waits for both variables. The next wait is not ended by them.
  p <- newTVarIO False
  q <- newTVarIO False
  box <- newEmptyMVar
  out <- newEmptyMVar
  _ <- forkIO (do
    atomically ((readTVar p >>= check) `orElse` (readTVar q >>= check))
    x <- takeMVar box
    putMVar out (x :: Int))
  yield
  atomically (writeTVar p True)
  atomically (writeTVar q True)
  yield
  yield
  early <- tryTakeMVar out
  print early
  putMVar box 9
  takeMVar out >>= print
  -- A child that nothing wakes ends in silence, and the main thread gets the exception.
  dead <- newTVarIO False
  _ <- forkIO (atomically (readTVar dead >>= check))
  e <- try (atomically (readTVar dead >>= check))
  print (e :: Either BlockedIndefinitelyOnSTM ())
  _ <- forkIO (atomically (readTVar dead >>= check))
  e' <- try (newEmptyMVar >>= takeMVar)
  print (e' :: Either BlockedIndefinitelyOnMVar ())
  -- A delay.
  d <- registerDelay 20000
  atomically (readTVar d >>= check)
  readTVarIO d >>= print
