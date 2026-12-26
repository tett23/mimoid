{-# LANGUAGE CApiFFI #-}
-- The foreign declarations of Golem.Cli.FontLicense (ADR 0184 A3), copied from
-- golem 22a95e26a, with the types that they name.
module FontLicense where

import Foreign
import Foreign.C.ConstPtr
import Foreign.C.String
import Foreign.C.Types

foreign import ccall safe "golem_lock_font_output" lockDirectory :: CInt -> IO CInt
foreign import ccall safe "golem_replace_font_output" replaceOutput :: CString -> CString -> CInt -> IO CInt
