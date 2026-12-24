-- The exceptions of failed host effects (ADR 0140, ADR 0196).
module GHC.Internal.IOError (ioErrFromCode) where

import Control.Exception (IOErrorType (..), IOException (..))

ioErrFromCode :: String -> Maybe String -> Int -> IOException
ioErrFromCode loc mpath rc =
  if rc == (-1)
    then IOException DoesNotExistError loc "No such file or directory" Nothing mpath
    else if rc == (-2)
      then IOException PermissionError loc "Permission denied" Nothing mpath
      else IOException UnsupportedOperation loc "" Nothing mpath
