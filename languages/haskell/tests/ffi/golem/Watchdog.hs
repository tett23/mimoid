{-# LANGUAGE CApiFFI #-}
-- The foreign declarations of Golem.TestSupport.Watchdog (ADR 0184 A3), copied from
-- golem 22a95e26a, with the types that they name.
module Watchdog where

import Foreign
import Foreign.C.ConstPtr
import Foreign.C.String
import Foreign.C.Types

foreign import capi unsafe "golem_watchdog.h golem_watchdog_start" c_start :: CLong -> IO CInt
foreign import capi unsafe "golem_watchdog.h golem_watchdog_enter" c_enter :: CString -> IO CInt
foreign import capi unsafe "golem_watchdog.h golem_watchdog_acquire" c_acquire :: CString -> IO CInt
foreign import capi unsafe "golem_watchdog.h golem_watchdog_leave" c_leave :: CInt -> IO ()
foreign import capi unsafe "golem_watchdog.h golem_watchdog_beat" c_beat :: IO ()
