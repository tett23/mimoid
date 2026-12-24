{-# LANGUAGE Trustworthy #-}
-- Copyright   :  (c) The University of Glasgow 2001

module Data.Array (
    module Data.Ix, -- export all of Ix
    Array,          -- Array type is abstract

    array,          -- :: (Ix a) => (a,a) -> [(a,b)] -> Array a b
    listArray,      -- :: (Ix a) => (a,a) -> [b] -> Array a b
    accumArray,     -- :: (Ix a) => (b -> c -> b) -> b -> (a,a) -> [(a,c)] -> Array a b
    (!),            -- :: (Ix a) => Array a b -> a -> b
    bounds,         -- :: (Ix a) => Array a b -> (a,a)
    indices,        -- :: (Ix a) => Array a b -> [a]
    elems,          -- :: (Ix a) => Array a b -> [b]
    assocs,         -- :: (Ix a) => Array a b -> [(a,b)]
    (//),           -- :: (Ix a) => Array a b -> [(a,b)] -> Array a b
    accum,          -- :: (Ix a) => (b -> c -> b) -> Array a b -> [(a,c)] -> Array a b
    ixmap,          -- :: (Ix a, Ix b) => (a,a) -> (a -> b) -> Array b c -> Array a b

  ) where

import Data.Ix
import GHC.Arr  -- Most of the hard work is done here

