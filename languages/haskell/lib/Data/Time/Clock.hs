-- Made from lib/Data/Time/Clock.hs of time-1.12.2 by
-- scripts/import-time.sh and scripts/time.patch (ADR 0202). Do not edit.
--

{-# LANGUAGE Safe #-}

module Data.Time.Clock (
    module Data.Time.Clock.Internal.UniversalTime,
    module Data.Time.Clock.Internal.DiffTime,
    module Data.Time.Clock.Internal.UTCTime,
    module Data.Time.Clock.Internal.NominalDiffTime,
    module Data.Time.Clock.Internal.UTCDiff,
) where

import Data.Time.Clock.Internal.DiffTime
import Data.Time.Clock.Internal.NominalDiffTime
import Data.Time.Clock.Internal.UTCDiff
import Data.Time.Clock.Internal.UTCTime
import Data.Time.Clock.Internal.UniversalTime
import Data.Time.Format.Parse ()
import Data.Time.LocalTime ()
