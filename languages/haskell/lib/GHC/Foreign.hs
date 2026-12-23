-- GHC.Foreign (ADR 0184). The encoding is always UTF-8; see GHC.IO.Encoding.
module GHC.Foreign
  ( newCString
  , newCStringLen
  , peekCString
  , peekCStringLen
  , withCString
  , withCStringLen
  , CString
  , CStringLen
  ) where

import Foreign.C.String (CString, CStringLen)
import Foreign.C.String (CString, CStringLen)
import qualified Foreign.C.String as C
import GHC.IO.Encoding (TextEncoding)

newCString :: TextEncoding -> String -> IO CString
newCString _ = C.newCString

newCStringLen :: TextEncoding -> String -> IO CStringLen
newCStringLen _ = C.newCStringLen

peekCString :: TextEncoding -> CString -> IO String
peekCString _ = C.peekCString

peekCStringLen :: TextEncoding -> CStringLen -> IO String
peekCStringLen _ = C.peekCStringLen

withCString :: TextEncoding -> String -> (CString -> IO a) -> IO a
withCString _ = C.withCString

withCStringLen :: TextEncoding -> String -> (CStringLen -> IO a) -> IO a
withCStringLen _ = C.withCStringLen
