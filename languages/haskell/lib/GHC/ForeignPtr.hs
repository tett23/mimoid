{-# LANGUAGE MagicHash #-}
-- GHC.ForeignPtr (ADR 0132): ForeignPtr representation for Cbor.Direct.
module GHC.ForeignPtr
  ( ForeignPtr (..)
  , ForeignPtrContents (..)
  ) where

import GHC.Exts (Addr#)

data ForeignPtrContents = PlainForeignPtr
data ForeignPtr a = ForeignPtr Addr# ForeignPtrContents
