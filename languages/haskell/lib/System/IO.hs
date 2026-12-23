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
  ) where

import Control.Exception (throwIO)
import GHC.IO.Encoding (TextEncoding, utf8)
import GHC.Internal.Handle (Handle, handleNumber, stderr, stdin, stdout)
import GHC.Internal.IOError (ioErrFromCode)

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
