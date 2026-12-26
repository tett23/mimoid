{-# LANGUAGE CApiFFI #-}
-- The foreign declarations of Golem.Plugin (ADR 0184 A3), copied from
-- golem 22a95e26a, with the types that they name.
module Plugin where

import Foreign
import Foreign.C.ConstPtr
import Foreign.C.String
import Foreign.C.Types

data CPlugin

foreign import capi safe "golem_plugin.h golem_plugin_load" c_load :: Ptr Word8 -> CSize -> Ptr CString -> IO (Ptr CPlugin)
foreign import capi unsafe "golem_plugin.h &golem_plugin_free" c_free :: FunPtr (Ptr CPlugin -> IO ())
foreign import capi unsafe "golem_plugin.h golem_plugin_import_count" c_importCount :: Ptr CPlugin -> IO CInt
foreign import capi unsafe "golem_plugin.h golem_plugin_import_name" c_importName :: Ptr CPlugin -> CInt -> IO CString
foreign import capi unsafe "golem_plugin.h golem_plugin_has_export" c_hasExport :: Ptr CPlugin -> CString -> IO CInt
foreign import capi safe "golem_plugin.h golem_plugin_call"
  c_call :: Ptr CPlugin -> CInt -> Word64 -> Int64 -> Ptr Word8 -> CSize -> Ptr (Ptr Word8) -> Ptr CSize -> Ptr Word32 -> Ptr Word64 -> Ptr CString -> IO CInt
foreign import capi unsafe "golem_plugin.h golem_plugin_free_bytes" c_freeBytes :: Ptr a -> IO ()
