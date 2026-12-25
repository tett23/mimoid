-- A transaction waits for a value that another thread evaluates, and what it read changes.
import Control.Concurrent
import Control.Concurrent.STM
import Control.Exception
import GHC.Conc (unsafeIOToSTM)
import System.IO.Unsafe (unsafePerformIO)

slow :: Int -> Int
slow n = unsafePerformIO (threadDelay 100000 >> return n)

main :: IO ()
main = do
  a <- newTVarIO (1 :: Int)
  b <- newTVarIO (1 :: Int)
  let s = slow 0
  -- This thread evaluates `s`, and the transaction below waits for it.
  _ <- forkIO (evaluate s >> return ())
  yield
  tries <- newMVar (0 :: Int)
  out <- newEmptyMVar
  _ <- forkIO (atomically (do
    unsafeIOToSTM (modifyMVar_ tries (return . (+ 1)))
    x <- readTVar a
    y <- if x + s > 0 then readTVar b else return 0
    -- With values of two moments this does not end.
    if x /= y then let loop i = if i < (0 :: Integer) then return () else loop (i + 1) in loop 1 else return ()
    writeTVar a (x + 10)
    return (x, y)) >>= putMVar out)
  yield
  atomically (writeTVar a 2 >> writeTVar b 2)
  takeMVar out >>= print
  readTVarIO a >>= print
  readMVar tries >>= print
