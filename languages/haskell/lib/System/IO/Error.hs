-- System.IO.Error (ADR 0137, ADR 0190).
module System.IO.Error
  ( IOError
  , IOErrorType (..)
  , userError
  , mkIOError
  , ioError
  , catchIOError
  , tryIOError
  , isAlreadyExistsError
  , isDoesNotExistError
  , isAlreadyInUseError
  , isPermissionError
  , isUserError
  , alreadyExistsErrorType
  , doesNotExistErrorType
  ) where

import GHC.Internal.Exception
import GHC.Internal.Handle (Handle)

hasType :: IOErrorType -> IOError -> Bool
hasType t (IOException u _ _ _ _) = t == u

isAlreadyExistsError, isDoesNotExistError, isAlreadyInUseError, isPermissionError, isUserError :: IOError -> Bool
isAlreadyExistsError = hasType AlreadyExistsError
isDoesNotExistError = hasType DoesNotExistError
isAlreadyInUseError = hasType AlreadyInUseError
isPermissionError = hasType PermissionError
isUserError = hasType UserError

alreadyExistsErrorType, doesNotExistErrorType :: IOErrorType
alreadyExistsErrorType = AlreadyExistsError
doesNotExistErrorType = DoesNotExistError

mkIOError :: IOErrorType -> String -> Maybe Handle -> Maybe FilePath -> IOError
mkIOError t loc h file = IOException t loc "" h file

catchIOError :: IO a -> (IOError -> IO a) -> IO a
catchIOError = catch

tryIOError :: IO a -> IO (Either IOError a)
tryIOError = try
