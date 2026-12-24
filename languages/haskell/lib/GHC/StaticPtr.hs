-- GHC.StaticPtr: the pointers that `static` makes (ADR 0183).
module GHC.StaticPtr
  ( StaticPtr
  , deRefStaticPtr
  , StaticKey
  , staticKey
  , StaticPtrInfo (..)
  , staticPtrInfo
  , IsStatic (..)
  ) where

import GHC.StaticPtr.Internal
