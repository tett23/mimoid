-- Made from Control/Concurrent/STM/TSem.hs of stm 2.5.3.1 by
-- scripts/import-stm.sh and scripts/stm.patch (ADR 0251). Do not edit.
--
-- Copyright   :  (c) The University of Glasgow 2012
-- License     :  BSD-style (see NOTICE)

{-# LANGUAGE DeriveDataTypeable #-}
module Control.Concurrent.STM.TSem
  ( TSem
  , newTSem

  , waitTSem

  , signalTSem
  , signalTSemN
  ) where

import Control.Concurrent.STM
import Control.Monad
import Data.Typeable
import Numeric.Natural

newtype TSem = TSem (TVar Integer)
  deriving (Eq, Typeable)

newTSem :: Integer -> STM TSem
newTSem i = fmap TSem (newTVar $! i)

waitTSem :: TSem -> STM ()
waitTSem (TSem t) = do
  i <- readTVar t
  when (i <= 0) retry
  writeTVar t $! (i-1)

signalTSem :: TSem -> STM ()
signalTSem (TSem t) = do
  i <- readTVar t
  writeTVar t $! i+1

signalTSemN :: Natural -> TSem -> STM ()
signalTSemN 0 _ = return ()
signalTSemN 1 s = signalTSem s
signalTSemN n (TSem t) = do
  i <- readTVar t
  writeTVar t $! i+(toInteger n)
