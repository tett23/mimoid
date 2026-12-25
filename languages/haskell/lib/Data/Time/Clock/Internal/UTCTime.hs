-- Made from lib/Data/Time/Clock/Internal/UTCTime.hs of time-1.12.2 by
-- scripts/import-time.sh and scripts/time.patch (ADR 0202). Do not edit.
--

{-# LANGUAGE Safe #-}

module Data.Time.Clock.Internal.UTCTime (

    UTCTime (..),
) where

import Control.DeepSeq
import Data.Typeable (Typeable)
import Data.Time.Calendar.Days
import Data.Time.Clock.Internal.DiffTime

data UTCTime = UTCTime
    { utctDay :: Day
    , utctDayTime :: DiffTime
    }
    deriving (Typeable)

instance NFData UTCTime where
    rnf (UTCTime d t) = rnf d `seq` rnf t `seq` ()

instance Eq UTCTime where
    (UTCTime da ta) == (UTCTime db tb) = (da == db) && (ta == tb)

instance Ord UTCTime where
    compare (UTCTime da ta) (UTCTime db tb) =
        case (compare da db) of
            EQ -> compare ta tb
            cmp -> cmp
