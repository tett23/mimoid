{-# LANGUAGE CApiFFI #-}
-- The foreign declarations of Golem.Driver (ADR 0184 A3), copied from
-- golem 22a95e26a, with the types that they name.
module Driver where

import Foreign
import Foreign.C.ConstPtr
import Foreign.C.String
import Foreign.C.Types

foreign import ccall safe "golem_project_key" projectKey :: CWString -> CWString -> CInt -> IO CInt
foreign import ccall safe "golem_lock_project" lockProject :: CWString -> IO (Ptr ())
foreign import ccall safe "golem_unlock_project" unlockProject :: Ptr () -> IO ()
foreign import ccall safe "golem_lock_directory" lockDirectory :: CInt -> IO CInt
foreign import ccall safe "golem_clean_finder_info" cleanFinderInfoAt :: CString -> CString -> IO CInt
