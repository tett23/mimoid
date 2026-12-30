-- Control.Concurrent (ADR 0216). The threads run one at a time, each on a thread of the system.
module Control.Concurrent
  ( ThreadId
  , myThreadId
  , forkIO
  , forkIOWithUnmask
  , forkFinally
  , throwTo
  , killThread
  , yield
  , threadDelay
  , getNumCapabilities
  , rtsSupportsBoundThreads
  , runInBoundThread
  , module Control.Concurrent.MVar
  ) where

import Control.Concurrent.MVar
import GHC.Internal.Conc

getNumCapabilities :: IO Int
getNumCapabilities = return 1

rtsSupportsBoundThreads :: Bool
rtsSupportsBoundThreads = False

-- What GHC does in a program that is linked without `-threaded`.
runInBoundThread :: IO a -> IO a
runInBoundThread _ = ioError (userError
  "RTS doesn't support multiple OS threads (use ghc -threaded when linking)")
