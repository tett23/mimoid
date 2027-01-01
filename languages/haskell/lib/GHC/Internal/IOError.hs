{-# LANGUAGE BangPatterns #-}
-- The exceptions of failed host effects (ADR 0140, ADR 0196).
module GHC.Internal.IOError (ioErrFromCode, handleError) where

import GHC.Internal.Exception (IOErrorType (..), IOException (..), Prim'Str, unpackStr)
import GHC.Internal.Handle (Handle, handleName)

prim'strPack :: String -> Prim'Str

-- The failure `rc` of the function `loc` with a file.
ioErrFromCode :: String -> Maybe String -> Int -> IOException
ioErrFromCode loc = failure loc Nothing

-- The failure `rc` of the function `loc` with a handle, which gives the file.
handleError :: String -> Handle -> Int -> IOException
handleError loc h = failure loc (Just h) (Just (handleName h))

-- The parts are strict: a part that waits for its value takes more code, and every program has
-- this function.
failure :: String -> Maybe Handle -> Maybe String -> Int -> IOException
failure loc h file rc = case kindOf rc of
  !kind -> case unpackStr (descriptionOf rc) of
    !description -> IOError h kind loc description Nothing file

kindOf :: Int -> IOErrorType
kindOf rc = case negate rc of
  1 -> DoesNotExistError
  2 -> PermissionError
  4 -> AlreadyExistsError
  5 -> AlreadyInUseError
  6 -> FullError
  7 -> InappropriateType
  8 -> ResourceVanished
  9 -> IllegalOperation
  10 -> IllegalOperation
  11 -> EOFError
  12 -> UnsatisfiedConstraints
  13 -> InvalidArgument
  14 -> InappropriateType
  _ -> UnsupportedOperation

-- The kind tells the rest.
descriptionOf :: Int -> Prim'Str
descriptionOf rc = case negate rc of
  9 -> prim'strPack "handle is closed"
  10 -> prim'strPack "handle is not open for this direction"
  _ -> prim'strPack ""
