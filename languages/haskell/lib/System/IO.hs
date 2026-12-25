-- System.IO (ADR 0069, ADR 0135, ADR 0140, ADR 0196).
module System.IO
  ( IO
  , Handle
  , stdin
  , stdout
  , stderr
  , putStr
  , putStrLn
  , hPutStr
  , hPutStrLn
  , print
  , FilePath
  , TextEncoding
  , utf8
  , fixIO
  ) where

import Control.Exception (throwIO)
import Data.IORef (newIORef, readIORef, writeIORef)
import GHC.IO.Encoding (TextEncoding, utf8)
import GHC.Internal.Handle (Handle, handleNumber, stderr, stdin, stdout)
import GHC.Internal.IOError (ioErrFromCode)
import System.IO.Unsafe (unsafePerformIO)

prim'hPutStr :: Int -> String -> IO Int

hPutStr :: Handle -> String -> IO ()
hPutStr h s = do
  rc <- prim'hPutStr (handleNumber h) s
  if rc < 0
    then throwIO (ioErrFromCode "hPutStr" Nothing rc)
    else return ()

-- One write: nothing of the line is written if the string fails.
hPutStrLn :: Handle -> String -> IO ()
hPutStrLn h s = hPutStr h (s ++ "\n")

-- The action gets its own result, which it must not evaluate before it ends.
fixIO :: (a -> IO a) -> IO a
fixIO k = do
  ref <- newIORef (errorWithoutStackTrace "cyclic evaluation in fixIO")
  let answer = unsafePerformIO (readIORef ref)
  result <- k answer
  writeIORef ref result
  return result
