{-# LANGUAGE MagicHash #-}
{-# LANGUAGE UnboxedTuples #-}
-- GHC.IO (ADR 0132): IO constructor and unIO for direct State# RealWorld threading.
module GHC.IO
  ( IO (..)
  , unIO
  , FilePath
  , catch
  , evaluate
  , throwIO
  , stToIO
  , unsafeDupablePerformIO
  , unsafeIOToST
  , unsafePerformIO
  , unsafeSTToIO
  ) where

import Control.Monad.ST (stToIO)
import Control.Monad.ST.Unsafe (unsafeIOToST, unsafeSTToIO)
import System.IO.Unsafe (unsafeDupablePerformIO, unsafePerformIO)
import Control.Exception (catch, evaluate, throwIO)
import Prelude (IO (..), FilePath)
import GHC.Exts (RealWorld, State#)

{-# INLINE unIO #-}
unIO :: IO a -> State# RealWorld -> (# State# RealWorld, a #)
unIO (IO f) s = f s
