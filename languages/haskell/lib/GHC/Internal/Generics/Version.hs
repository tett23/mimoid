{-# LANGUAGE DeriveGeneric, StandaloneDeriving #-}
-- The instance of Generic for Data.Version (ADR 0215). A program loads this module only when it
-- uses both.
module GHC.Internal.Generics.Version () where

import Data.Version (Version (..))
import GHC.Generics (Generic)

deriving instance Generic Version
