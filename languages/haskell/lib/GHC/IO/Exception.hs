-- GHC.IO.Exception: IO exception types matching GHC 9.10.3.
module GHC.IO.Exception
  ( IOErrorType (..)
  , IOException (..)
  , userError
  , ioError
  , ioException
  ) where

import GHC.Internal.Exception
  ( IOErrorType (..)
  , IOException (..)
  , ioError
  , throwIO
  , userError
  )

ioException :: IOException -> IO a
ioException = throwIO
