{-# LANGUAGE Safe #-}
-- Copyright   :  (c) The University of Glasgow 2011

module Data.Array.ST.Safe (
   STArray,             -- instance of: Eq, MArray
   runSTArray,

   STUArray,            -- instance of: Eq, MArray
   runSTUArray,

   module Data.Array.MArray.Safe,
 ) where

import Data.Array.ST
import Data.Array.MArray.Safe

