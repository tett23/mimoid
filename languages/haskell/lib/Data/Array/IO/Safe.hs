{-# LANGUAGE Safe #-}

-- Copyright   :  (c) The University of Glasgow 2001

module Data.Array.IO.Safe (
    IOArray,             -- instance of: Eq, Typeable

    IOUArray,            -- instance of: Eq, Typeable

    module Data.Array.MArray.Safe,

  ) where

import Data.Array.IO
import Data.Array.MArray.Safe
