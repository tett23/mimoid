{-# LANGUAGE CApiFFI #-}
-- The foreign declarations of the specimen program (ADR 0184 A3), copied from
-- golem 22a95e26a, with the types that they name.
module Specimen where

import Foreign
import Foreign.C.ConstPtr
import Foreign.C.String
import Foreign.C.Types

foreign import ccall safe "golem_specimen_isolate" isolate :: IO CInt
