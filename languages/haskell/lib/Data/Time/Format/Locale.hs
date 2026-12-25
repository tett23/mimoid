-- Made from lib/Data/Time/Format/Locale.hs of time-1.12.2 by
-- scripts/import-time.sh and scripts/time.patch (ADR 0202). Do not edit.
--

{-# LANGUAGE Safe #-}

module Data.Time.Format.Locale (
    TimeLocale (..),
    defaultTimeLocale,
    iso8601DateFormat,
    rfc822DateFormat,
) where

import Data.Time.LocalTime.Internal.TimeZone

data TimeLocale = TimeLocale
    {
      wDays :: [(String, String)]
    ,
      months :: [(String, String)]
    ,
      amPm :: (String, String)
    ,
      dateTimeFmt, dateFmt, timeFmt, time12Fmt :: String
    ,
      knownTimeZones :: [TimeZone]
    }
    deriving (Eq, Ord, Show)

defaultTimeLocale :: TimeLocale
defaultTimeLocale =
    TimeLocale
        { wDays =
            [ ("Sunday", "Sun")
            , ("Monday", "Mon")
            , ("Tuesday", "Tue")
            , ("Wednesday", "Wed")
            , ("Thursday", "Thu")
            , ("Friday", "Fri")
            , ("Saturday", "Sat")
            ]
        , months =
            [ ("January", "Jan")
            , ("February", "Feb")
            , ("March", "Mar")
            , ("April", "Apr")
            , ("May", "May")
            , ("June", "Jun")
            , ("July", "Jul")
            , ("August", "Aug")
            , ("September", "Sep")
            , ("October", "Oct")
            , ("November", "Nov")
            , ("December", "Dec")
            ]
        , amPm = ("AM", "PM")
        , dateTimeFmt = "%a %b %e %H:%M:%S %Z %Y"
        , dateFmt = "%m/%d/%y"
        , timeFmt = "%H:%M:%S"
        , time12Fmt = "%I:%M:%S %p"
        , knownTimeZones =
            [ TimeZone 0 False "UT"
            , TimeZone 0 False "GMT"
            , TimeZone (-5 * 60) False "EST"
            , TimeZone (-4 * 60) True "EDT"
            , TimeZone (-6 * 60) False "CST"
            , TimeZone (-5 * 60) True "CDT"
            , TimeZone (-7 * 60) False "MST"
            , TimeZone (-6 * 60) True "MDT"
            , TimeZone (-8 * 60) False "PST"
            , TimeZone (-7 * 60) True "PDT"
            ]
        }

{-# DEPRECATED iso8601DateFormat "use \"Data.Time.Format.ISO8601\" functions instead" #-}

iso8601DateFormat :: Maybe String -> String
iso8601DateFormat mTimeFmt =
    "%Y-%m-%d"
        ++ case mTimeFmt of
            Nothing -> ""
            Just fmt -> 'T' : fmt

rfc822DateFormat :: String
rfc822DateFormat = "%a, %_d %b %Y %H:%M:%S %Z"
