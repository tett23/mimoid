{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
-- Foreign.Marshal.Utils (ADR 0132).
module Foreign.Marshal.Utils
  ( copyBytes
  ) where

import Foreign.Ptr (Ptr (..))
import GHC.Exts (Int (..), copyAddrToAddrNonOverlapping#)
import GHC.IO (IO (..))

copyBytes :: Ptr a -> Ptr a -> Int -> IO ()
copyBytes (Ptr dst#) (Ptr src#) (I# len#) =
  if I# len# <= 0
    then pure ()
    else IO (\s0 -> (# copyAddrToAddrNonOverlapping# src# dst# len# s0, () #))
