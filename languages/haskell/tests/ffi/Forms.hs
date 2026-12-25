{-# LANGUAGE DeriveGeneric #-}
module Main where

import Control.Concurrent
import Control.Concurrent.STM
import Control.Exception
import Data.Binary
import qualified Data.ByteString.Lazy as L
import Foreign.C.Types
import GHC.Generics (Generic)

foreign import ccall "stdlib.h abs" c_abs :: CInt -> IO CInt

data T = T Int | U Bool T deriving (Eq, Generic, Show)

instance Binary T

main :: IO ()
main = do
  n <- c_abs (-3)
  let t = U True (T (fromIntegral n))
  print (L.unpack (encode t))
  print (decode (encode t) == t, decode (encode t) :: T)
  v <- newTVarIO 0
  done <- newEmptyMVar
  _ <- forkIO (atomically (writeTVar v n) >> putMVar done ())
  takeMVar done
  readTVarIO v >>= print
  r <- try (atomically retry) :: IO (Either BlockedIndefinitelyOnSTM ())
  print r
  -- The thread ends with the same exception, and writes nothing.
  _ <- forkIO (atomically retry)
  yield
  print n
