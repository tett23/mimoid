-- GHC.IO.Encoding (ADR 0184, ADR 0196).
module GHC.IO.Encoding
  ( TextEncoding (..)
  , utf8
  , char8
  , mkTextEncoding
  , getFileSystemEncoding
  , getForeignEncoding
  , getLocaleEncoding
  ) where

import GHC.Internal.Exception (IOErrorType (..), IOException (..), throwIO)

-- The number that the host keeps for a handle, and the name.
data TextEncoding = Prim'TextEncoding Int String

instance Show TextEncoding where
  show (Prim'TextEncoding _ name) = name

utf8, char8 :: TextEncoding
utf8 = Prim'TextEncoding 0 "UTF-8"
char8 = Prim'TextEncoding 2 "binary"

mkTextEncoding :: String -> IO TextEncoding
mkTextEncoding name = case name of
  "UTF-8" -> return utf8
  "UTF-8//ROUNDTRIP" -> return (Prim'TextEncoding 1 name)
  _ -> throwIO (IOError Nothing DoesNotExistError "mkTextEncoding" ("unknown encoding:" ++ name) Nothing Nothing)

getFileSystemEncoding, getForeignEncoding, getLocaleEncoding :: IO TextEncoding
getFileSystemEncoding = pure utf8
getForeignEncoding = pure utf8
getLocaleEncoding = pure utf8
