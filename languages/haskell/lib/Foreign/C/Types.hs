{-# LANGUAGE CPP #-}
-- Foreign.C.Types (ADR 0184). Each type has the instances of the type inside it. The widths
-- are those of the 64-bit targets of macOS and Linux.
module Foreign.C.Types
  ( CChar (..)
  , CSChar (..)
  , CUChar (..)
  , CShort (..)
  , CUShort (..)
  , CInt (..)
  , CUInt (..)
  , CLong (..)
  , CULong (..)
  , CLLong (..)
  , CULLong (..)
  , CSize (..)
  , CPtrdiff (..)
  , CWchar (..)
  , CBool (..)
  , CIntPtr (..)
  , CUIntPtr (..)
  , CFloat (..)
  , CDouble (..)
  ) where

import Data.Bits
import Data.Int (Int16, Int32, Int64, Int8)
import Data.Word (Word16, Word32, Word64, Word8)
import Foreign.Ptr (castPtr)
import Foreign.Storable (Storable (..))
import GHC.Internal.CInt (CInt (..))
import GHC.Ix (Ix (..))

#include "CTypes.h"

C_NUMBER(CChar, Int8)
C_INTEGRAL(CChar, Int8)

C_NUMBER(CSChar, Int8)
C_INTEGRAL(CSChar, Int8)

C_NUMBER(CUChar, Word8)
C_INTEGRAL(CUChar, Word8)

C_NUMBER(CShort, Int16)
C_INTEGRAL(CShort, Int16)

C_NUMBER(CUShort, Word16)
C_INTEGRAL(CUShort, Word16)

C_NUMBER_INSTANCES(CInt, Int32)
C_INTEGRAL(CInt, Int32)

C_NUMBER(CUInt, Word32)
C_INTEGRAL(CUInt, Word32)

C_NUMBER(CLong, Int64)
C_INTEGRAL(CLong, Int64)

C_NUMBER(CULong, Word64)
C_INTEGRAL(CULong, Word64)

C_NUMBER(CLLong, Int64)
C_INTEGRAL(CLLong, Int64)

C_NUMBER(CULLong, Word64)
C_INTEGRAL(CULLong, Word64)

C_NUMBER(CSize, Word64)
C_INTEGRAL(CSize, Word64)

C_NUMBER(CPtrdiff, Int64)
C_INTEGRAL(CPtrdiff, Int64)

C_NUMBER(CWchar, Int32)
C_INTEGRAL(CWchar, Int32)

C_NUMBER(CBool, Word8)
C_INTEGRAL(CBool, Word8)

C_NUMBER(CIntPtr, Int64)
C_INTEGRAL(CIntPtr, Int64)

C_NUMBER(CUIntPtr, Word64)
C_INTEGRAL(CUIntPtr, Word64)

C_NUMBER(CFloat, Float)
C_FLOATING(CFloat, Float)

C_NUMBER(CDouble, Double)
C_FLOATING(CDouble, Double)
