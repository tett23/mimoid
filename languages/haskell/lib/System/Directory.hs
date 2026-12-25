-- System.Directory (ADR 0137).
module System.Directory
  ( doesFileExist
  , pathIsSymbolicLink
  ) where

import Control.Exception (throwIO)
import GHC.Internal.IO (Prim'Bytes, encodePath)
import GHC.Internal.IOError (ioErrFromCode)

prim'doesFileExist :: Prim'Bytes -> IO Int
prim'pathIsSymbolicLink :: Prim'Bytes -> IO Int

doesFileExist :: FilePath -> IO Bool
doesFileExist path = do
  rc <- encodePath path >>= prim'doesFileExist
  return (rc == 1)

pathIsSymbolicLink :: FilePath -> IO Bool
pathIsSymbolicLink path = do
  rc <- encodePath path >>= prim'pathIsSymbolicLink
  if rc == 1
    then return True
    else if rc == 0
      then return False
      else throwIO (ioErrFromCode "pathIsSymbolicLink" (Just path) rc)
