-- System.Directory (ADR 0137).
module System.Directory
  ( doesFileExist
  , pathIsSymbolicLink
  ) where

import Control.Exception (IOErrorType (..), IOException (..), throwIO)

prim'doesFileExist :: String -> IO Int
prim'pathIsSymbolicLink :: String -> IO Int

doesFileExist :: FilePath -> IO Bool
doesFileExist path = do
  rc <- prim'doesFileExist path
  return (rc == 1)

pathIsSymbolicLink :: FilePath -> IO Bool
pathIsSymbolicLink path = do
  rc <- prim'pathIsSymbolicLink path
  if rc == 1
    then return True
    else if rc == 0
      then return False
      else if rc == (-1)
        then throwIO (IOException DoesNotExistError "pathIsSymbolicLink" "does not exist" (Just path))
        else if rc == (-2)
          then throwIO (IOException PermissionError "pathIsSymbolicLink" "permission denied" (Just path))
          else throwIO (IOException UnsupportedOperation "pathIsSymbolicLink" "unsupported operation" (Just path))
