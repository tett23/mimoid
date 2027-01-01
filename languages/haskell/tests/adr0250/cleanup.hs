-- I10: an exception at any place of a function that masks leaves nothing undone. The thread that
-- throws lets the other one run for one more turn in each round. So when every safepoint yields,
-- the exception comes at each of them, one after another.
module Main where

import Control.Concurrent
import Control.Concurrent.STM hiding (check)
import Control.Exception
import Control.Monad
import Data.IORef
import System.IO

rounds :: Int
rounds = 150

main :: IO ()
main = do
  writeFile "cleanup.txt" "text"
  check "modifyMVar_" (variable (\m -> modifyMVar_ m (return . (+ 1))))
  check "modifyMVar" (variable (\m -> modifyMVar m (\x -> return (x + 1, ()))))
  check "modifyMVarMasked_" (variable (\m -> modifyMVarMasked_ m (return . (+ 1))))
  check "modifyMVarMasked" (variable (\m -> modifyMVarMasked m (\x -> return (x + 1, ()))))
  check "withMVar" (variable (\m -> withMVar m (\_ -> return ())))
  check "withMVarMasked" (variable (\m -> withMVarMasked m (\_ -> return ())))
  check "swapMVar" (variable (\m -> () <$ swapMVar m 1))
  check "bracket" (resource (\open close -> bracket open (\_ -> close) return))
  check "bracket_" (resource (\open close -> bracket_ open close (return ())))
  check "bracketOnError" (resource (\open close ->
    bracketOnError open (\_ -> close) (\_ -> yield >> ioError (userError "stop"))
      `catch` \e -> const (return ()) (e :: IOException)))
  check "finally" (resource (\open close -> mask (\restore -> open >> (restore yield `finally` close))))
  check "withFile" file
  check "forkFinally" ends
  check "atomically" transaction
  check "retry" waiting

-- `round'` starts a thread, lets `strike` throw to it, and returns whether all is well.
check :: String -> ((ThreadId -> IO ()) -> IO Bool) -> IO ()
check name round' = do
  once <- forM [0 .. rounds - 1] $ \n -> round' (\t -> replicateM_ n yield >> killThread t)
  twice <- forM [0 .. rounds - 1] $ \n -> round' (\t -> do
    replicateM_ n yield
    _ <- forkIO (killThread t)
    killThread t)
  putStrLn (name ++ ": " ++ show (length (filter not once)) ++ " " ++ show (length (filter not twice)))

-- Runs `io` again and again in a thread until the exception comes, and then `after` in the same one.
struck :: IO () -> IO a -> (ThreadId -> IO ()) -> IO a
struck io after strike = do
  end <- newEmptyMVar
  t <- mask_ (forkIO (interrupted (forever (io >> yield)) >> after >>= putMVar end))
  strike t
  takeMVar end

-- In a thread that began with a mask, `io` runs without one.
interrupted :: IO () -> IO ()
interrupted io = interruptible io `catch` \e -> case e of
  ThreadKilled -> return ()
  _ -> throwIO e

variable :: (MVar Int -> IO ()) -> (ThreadId -> IO ()) -> IO Bool
variable io strike = do
  m <- newMVar 0
  struck (io m) (fmap not (isEmptyMVar m)) strike

-- What was opened is closed. The two do not wait, so they end when they have begun.
resource :: (IO () -> IO () -> IO ()) -> (ThreadId -> IO ()) -> IO Bool
resource io strike = do
  count <- newIORef (0 :: Int)
  let add n = atomicModifyIORef' count (\x -> (x + n, ()))
  struck (io (add 1) (add (-1))) (fmap (== 0) (readIORef count)) strike

-- The handle that the action got last is closed.
file :: (ThreadId -> IO ()) -> IO Bool
file strike = do
  lastOne <- newIORef Nothing
  let use h = writeIORef lastOne (Just h) >> yield
      closed = readIORef lastOne >>= maybe (return True) (\h -> do
        r <- try (hFlush h) :: IO (Either IOException ())
        return (either (const True) (const False) r))
  struck (withFile "cleanup.txt" AppendMode use) closed strike

-- The second action runs even if the thread is stopped before it has begun.
ends :: (ThreadId -> IO ()) -> IO Bool
ends strike = do
  end <- newEmptyMVar
  t <- forkFinally (forever yield) (putMVar end . either (const True) id)
  strike t
  takeMVar end

-- The next transaction of the thread is not a nested one.
transaction, waiting :: (ThreadId -> IO ()) -> IO Bool
transaction strike = do
  v <- newTVarIO (0 :: Int)
  struck (atomically (modifyTVar' v (+ 1))) (succeeds (() <$ readTVar v)) strike
waiting strike = do
  v <- newTVarIO (0 :: Int)
  struck (atomically (readTVar v >>= \x -> if x > 0 then return () else retry)) (succeeds (writeTVar v 1)) strike

succeeds :: STM () -> IO Bool
succeeds t = fmap (either (\e -> const False (e :: SomeException)) (const True)) (try (atomically t))
