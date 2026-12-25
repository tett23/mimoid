{-# LANGUAGE CPP #-}
-- The types of POSIX that `System.Process` names (ADR 0216). macOS and Linux have the same.
module GHC.Internal.Posix (CPid (..), CGid (..), CUid (..)) where

import Data.Bits
import Data.Int (Int32)
import Data.Word (Word32)
import Foreign.Ptr (castPtr)
import Foreign.Storable (Storable (..))
import GHC.Ix (Ix (..))

#include "CTypes.h"

C_NUMBER(CPid, Int32)
C_INTEGRAL(CPid, Int32)

C_NUMBER(CGid, Word32)
C_INTEGRAL(CGid, Word32)

C_NUMBER(CUid, Word32)
C_INTEGRAL(CUid, Word32)
