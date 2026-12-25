-- System.IO (ADR 0069, ADR 0135, ADR 0140, ADR 0196).
module System.IO
  ( IO
  , Handle
  , stdin
  , stdout
  , stderr
  , putStr
  , putStrLn
  , print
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
  ) where

import GHC.IO.Encoding (TextEncoding, char8, mkTextEncoding, utf8)
import GHC.Internal.Handle (Handle, stderr, stdin, stdout)
import GHC.Internal.IO
