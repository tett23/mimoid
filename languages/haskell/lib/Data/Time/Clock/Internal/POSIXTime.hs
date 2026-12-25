-- Made from lib/Data/Time/Clock/Internal/POSIXTime.hs of time-1.12.2 by
-- scripts/import-time.sh and scripts/time.patch (ADR 0202). Do not edit.
--

{-# LANGUAGE Safe #-}

module Data.Time.Clock.Internal.POSIXTime where

import Data.Time.Clock.Internal.NominalDiffTime

posixDayLength :: NominalDiffTime
posixDayLength = nominalDay

type POSIXTime = NominalDiffTime
