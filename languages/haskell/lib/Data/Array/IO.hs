{-# LANGUAGE MagicHash, Trustworthy #-}

-- Copyright   :  (c) The University of Glasgow 2001

module Data.Array.IO (
    IOArray,             -- instance of: Eq, Typeable

    IOUArray,            -- instance of: Eq, Typeable

    module Data.Array.MArray,

  ) where

import Data.Array.Base
import Data.Array.IO.Internals
import Data.Array.MArray
