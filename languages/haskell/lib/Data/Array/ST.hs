{-# LANGUAGE RankNTypes, Trustworthy #-}
-- Copyright   :  (c) The University of Glasgow 2001

module Data.Array.ST (
   STArray,             -- instance of: Eq, MArray
   runSTArray,

   STUArray,            -- instance of: Eq, MArray
   runSTUArray,

   module Data.Array.MArray,
 ) where

import Data.Array.Base  ( STUArray, UArray, unsafeFreezeSTUArray )
import Data.Array.MArray
import Control.Monad.ST ( ST, runST )

import GHC.Arr          ( STArray, Array, unsafeFreezeSTArray )

runSTArray :: (forall s . ST s (STArray s i e)) -> Array i e
runSTArray st = runST (st >>= unsafeFreezeSTArray)

runSTUArray :: (forall s . ST s (STUArray s i e)) -> UArray i e
runSTUArray st = runST (st >>= unsafeFreezeSTUArray)

