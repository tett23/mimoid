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
  , isFullError
  , isEOFError
  , isIllegalOperation
  , isPermissionError
  , isResourceVanishedError
  , isUserError
  , alreadyExistsErrorType
  , doesNotExistErrorType
  , alreadyInUseErrorType
  , fullErrorType
  , eofErrorType
  , illegalOperationErrorType
  , permissionErrorType
  , userErrorType
  , resourceVanishedErrorType
  ) where

import GHC.Internal.Exception
import GHC.Internal.Handle (Handle)

hasType :: IOErrorType -> IOError -> Bool
hasType t (IOException u _ _ _ _) = t == u

isAlreadyExistsError, isDoesNotExistError, isAlreadyInUseError, isFullError, isEOFError, isIllegalOperation, isPermissionError, isResourceVanishedError, isUserError :: IOError -> Bool
isAlreadyExistsError = hasType AlreadyExistsError
isDoesNotExistError = hasType DoesNotExistError
isAlreadyInUseError = hasType AlreadyInUseError
isFullError = hasType FullError
isEOFError = hasType EOFError
isIllegalOperation = hasType IllegalOperation
isPermissionError = hasType PermissionError
isResourceVanishedError = hasType ResourceVanished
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

alreadyInUseErrorType, fullErrorType, eofErrorType, illegalOperationErrorType, permissionErrorType, userErrorType, resourceVanishedErrorType :: IOErrorType
alreadyInUseErrorType = AlreadyInUseError
fullErrorType = FullError
eofErrorType = EOFError
illegalOperationErrorType = IllegalOperation
permissionErrorType = PermissionError
userErrorType = UserError
resourceVanishedErrorType = ResourceVanished
