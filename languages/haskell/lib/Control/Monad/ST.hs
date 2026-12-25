-- The state thread monad (ADR 0049); see Control.Monad.ST.Unsafe.
module Control.Monad.ST (ST, runST, fixST, stToIO, RealWorld) where

import Control.Monad.ST.Unsafe (unsafeSTToIO)
import Data.STRef (newSTRef, readSTRef, writeSTRef)
import GHC.Exts (RealWorld)
import GHC.ST (ST (..), runST)
import Prelude (IO (..), Monad (..), errorWithoutStackTrace)
import System.IO.Unsafe (unsafePerformIO)

{-# INLINE stToIO #-}
stToIO :: ST RealWorld a -> IO a
stToIO (ST m) = IO m

-- The action gets its own result, which it must not evaluate before it ends. An action of ST
-- evaluates its result (ADR 0292), so the read is not an action like in GHC.
fixST :: (a -> ST s a) -> ST s a
fixST k = do
  ref <- newSTRef (errorWithoutStackTrace "<<loop>>")
  let answer = unsafePerformIO (unsafeSTToIO (readSTRef ref))
  result <- k answer
  writeSTRef ref result
  return result
