-- The monotonic clock (ADR 0214).
module GHC.Clock (getMonotonicTimeNSec, getMonotonicTime) where

import Data.Word (Word64)
import GHC.Internal.Exception (throwIO)
import GHC.Internal.IOError (ioErrFromCode)

prim'monotonicNow :: IO Int

getMonotonicTimeNSec :: IO Word64
getMonotonicTimeNSec = do
  ns <- prim'monotonicNow
  if ns == minBound
    then throwIO (ioErrFromCode "getMonotonicTimeNSec" Nothing (-3))
    else return (fromIntegral ns)

getMonotonicTime :: IO Double
getMonotonicTime = do
  ns <- getMonotonicTimeNSec
  return (fromIntegral ns / 1000000000)
