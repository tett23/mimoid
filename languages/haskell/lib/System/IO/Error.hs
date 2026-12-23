-- System.IO.Error (ADR 0137).
module System.IO.Error
  ( IOError
  , IOErrorType (..)
  , isPermissionError
  , isDoesNotExistError
  , mkIOError
  , ioError
  ) where

import Control.Exception (IOErrorType (..), IOException (..), ioError)

type IOError = IOException

isPermissionError :: IOError -> Bool
isPermissionError (IOException t _ _ _) = t == PermissionError

isDoesNotExistError :: IOError -> Bool
isDoesNotExistError (IOException t _ _ _) = t == DoesNotExistError

mkIOError :: IOErrorType -> String -> Maybe String -> IOError
mkIOError t desc mfn = IOException t "" desc mfn

