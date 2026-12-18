{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
-- Data.Text.Foreign (ADR 0132): UTF-8 byte length and direct pointer copy.
module Data.Text.Foreign
  ( lengthWord8
  , unsafeCopyToPtr
  ) where

import Data.Array.Byte (ByteArray (..))
import Data.Text.Internal (Text (..))
import Data.Word (Word8)
import Foreign.Ptr (Ptr (..))
import GHC.Exts (Int (..), copyByteArrayToAddr#)
import GHC.IO (IO (..))

lengthWord8 :: Text -> Int
lengthWord8 (Text _ _ len) = len

unsafeCopyToPtr :: Text -> Ptr Word8 -> IO ()
unsafeCopyToPtr (Text (ByteArray ba#) (I# off#) (I# len#)) (Ptr dst#) =
  IO (\s0 -> (# copyByteArrayToAddr# ba# off# dst# len# s0, () #))
