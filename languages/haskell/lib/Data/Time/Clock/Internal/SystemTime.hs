-- Made from lib/Data/Time/Clock/Internal/SystemTime.hs of time-1.12.2 by
-- scripts/import-time.sh and scripts/time.patch (ADR 0202). Do not edit.
--

{-# LANGUAGE Safe #-}

module Data.Time.Clock.Internal.SystemTime (
    SystemTime (..),
) where

import Control.DeepSeq
import Data.Typeable (Typeable)
import Data.Int (Int64)
import Data.Word

data SystemTime = MkSystemTime
    { systemSeconds :: {-# UNPACK #-} !Int64
    , systemNanoseconds :: {-# UNPACK #-} !Word32
    }
    deriving (Eq, Ord, Show, Typeable)

instance NFData SystemTime where
    rnf a = a `seq` ()
