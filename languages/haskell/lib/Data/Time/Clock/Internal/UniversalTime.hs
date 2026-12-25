-- Made from lib/Data/Time/Clock/Internal/UniversalTime.hs of time-1.12.2 by
-- scripts/import-time.sh and scripts/time.patch (ADR 0202). Do not edit.
--

{-# LANGUAGE Safe #-}

module Data.Time.Clock.Internal.UniversalTime (

    UniversalTime (..),
) where

import Control.DeepSeq
import Data.Typeable (Typeable)

newtype UniversalTime = ModJulianDate
    { getModJulianDate :: Rational
    }
    deriving (Eq, Ord, Typeable)

instance NFData UniversalTime where
    rnf (ModJulianDate a) = rnf a
