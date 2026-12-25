-- The state thread monad (ADR 0049); see Control.Monad.ST.Unsafe.
module Control.Monad.ST (ST, runST, fixST, stToIO, RealWorld) where

import Control.Monad.ST.Unsafe (unsafeInterleaveST)
import Data.STRef (newSTRef, readSTRef, writeSTRef)
import GHC.Exts (RealWorld)
import GHC.ST (ST (..), runST)
import Prelude (IO (..), Monad (..), errorWithoutStackTrace)

{-# INLINE stToIO #-}
stToIO :: ST RealWorld a -> IO a
stToIO (ST m) = IO m

-- The action gets its own result, which it must not evaluate before it ends.
fixST :: (a -> ST s a) -> ST s a
fixST k = do
  ref <- newSTRef (errorWithoutStackTrace "<<loop>>")
  answer <- unsafeInterleaveST (readSTRef ref)
  result <- k answer
  writeSTRef ref result
  return result
