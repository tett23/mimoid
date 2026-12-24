-- Data.Typeable (ADR 0190).
module Data.Typeable
  ( Typeable
  , TypeRep
  , Proxy (..)
  , typeOf
  , typeRep
  , cast
  , gcast
  ) where

import Data.Proxy (Proxy (..))
import GHC.Internal.Exception (TypeRep, Typeable, cast, gcast, typeOf, typeRep)
