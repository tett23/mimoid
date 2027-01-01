-- System.Timeout (root ADR 0250).
module System.Timeout
  ( Timeout (..)
  , timeout
  ) where

import Control.Concurrent (forkIOWithUnmask, killThread, myThreadId, threadDelay, throwTo)
import Control.Exception
  ( Exception (..)
  , asyncExceptionFromException
  , asyncExceptionToException
  , bracket
  , catch
  , throwIO
  , uninterruptibleMask_
  )
import Data.IORef (IORef, newIORef)

prim'sameIORef :: IORef a -> IORef a -> Bool

-- | Exception thrown by 'timeout' to stop an action that outlasts its deadline.
newtype Timeout = Timeout (IORef ())

instance Eq Timeout where
  Timeout a == Timeout b = prim'sameIORef a b

instance Show Timeout where
  showsPrec _ _ = showString "<<timeout>>"

instance Exception Timeout where
  toException = asyncExceptionToException
  fromException = asyncExceptionFromException

-- | Wrap an 'IO' computation to time out and return 'Nothing' if no result is produced
-- within @n@ microseconds. A negative @n@ runs the computation directly; @0@ returns
-- 'Nothing' without executing it.
timeout :: Int -> IO a -> IO (Maybe a)
timeout n f
  | n < 0 = fmap Just f
  | n == 0 = return Nothing
  | otherwise = do
      pid <- myThreadId
      tag <- newIORef ()
      let ex = Timeout tag
      catch
        (bracket
          (forkIOWithUnmask $ \unmask -> unmask (threadDelay n >> throwTo pid ex))
          (\tid -> uninterruptibleMask_ (killThread tid))
          (\_ -> fmap Just f))
        (\e -> if e == ex then return Nothing else throwIO e)
