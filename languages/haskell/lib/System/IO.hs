-- System.IO (ADR 0069, ADR 0135, ADR 0140, ADR 0196, ADR 0197). The compiler
-- adds `readIO` and `readLn` for a program that reads values.
module System.IO
  ( IO
  , Handle
  , stdin
  , stdout
  , stderr
  , putStr
  , putStrLn
  , print
  , putChar
  , getChar
  , getLine
  , getContents
  , interact
  , hPutStr
  , hPutStrLn
  , FilePath
  , IOMode (..)
  , openFile
  , openBinaryFile
  , withFile
  , withBinaryFile
  , hClose
  , readFile
  , writeFile
  , appendFile
  , hGetChar
  , hGetLine
  , hGetContents
  , hGetContents'
  , hWaitForInput
  , BufferMode (..)
  , hSetBuffering
  , hFlush
  , hSetBinaryMode
  , hSetEncoding
  , TextEncoding
  , utf8
  , char8
  , mkTextEncoding
  , fixIO
  ) where

import Data.IORef (newIORef, readIORef, writeIORef)
import GHC.IO.Encoding (TextEncoding, char8, mkTextEncoding, utf8)
import GHC.Internal.Handle (Handle, stderr, stdin, stdout)
import GHC.Internal.IO
import System.IO.Unsafe (unsafePerformIO)

-- The action gets its own result, which it must not evaluate before it ends.
fixIO :: (a -> IO a) -> IO a
fixIO k = do
  ref <- newIORef (errorWithoutStackTrace "cyclic evaluation in fixIO")
  let answer = unsafePerformIO (readIORef ref)
  result <- k answer
  writeIORef ref result
  return result
