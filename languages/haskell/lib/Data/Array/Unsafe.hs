-- Copyright   :  (c) The University of Glasgow 2011

module Data.Array.Unsafe (
    castSTUArray,  -- :: STUArray s i a -> ST s (STUArray s i b)
    castIOUArray,  -- :: IOUArray i a -> IO (IOUArray i b)

    unsafeFreeze,  -- :: (Ix i, MArray a e m, IArray b e) => a i e -> m (b i e)
    unsafeThaw,    -- :: (Ix i, IArray a e, MArray b e m) => a i e -> m (b i e)

  ) where

import Data.Array.Base ( castSTUArray, unsafeFreeze, unsafeThaw )
import Data.Array.IO.Internals ( castIOUArray )

