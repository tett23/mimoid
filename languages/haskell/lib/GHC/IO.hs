{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
-- GHC.IO (ADR 0132): IO constructor and unIO for direct State# RealWorld threading.
module GHC.IO
  ( IO (..)
  , unIO
  ) where

import Prelude (IO (..))
import GHC.Exts (RealWorld, State#)

{-# INLINE unIO #-}
unIO :: IO a -> State# RealWorld -> (# State# RealWorld, a #)
unIO (IO f) s = f s
