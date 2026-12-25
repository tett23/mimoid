-- The public functions of the modules of ADR 0202, with their types in GHC 9.10.3.
module Main (main) where

import Data.Fixed
import Data.Time
import Data.Time.Calendar.Julian
import Data.Time.Calendar.Month
import Data.Time.Calendar.OrdinalDate
import Data.Time.Calendar.Quarter
import Data.Time.Calendar.WeekDate
import Data.Time.Clock.POSIX
import Data.Time.Clock.System
import Data.Time.Clock.TAI
import Data.Time.Format.ISO8601
import Data.Time.Format.Internal
import Data.Proxy (Proxy)
import Text.ParserCombinators.ReadP (ReadP)
import qualified Data.Fixed
import qualified Data.Time
import qualified Data.Time.Calendar
import qualified Data.Time.Calendar.MonthDay
import qualified Data.Time.Calendar.OrdinalDate
import qualified Data.Time.Calendar.WeekDate
import qualified Data.Time.Calendar.Julian
import qualified Data.Time.Calendar.Easter
import qualified Data.Time.Calendar.Month
import qualified Data.Time.Calendar.Quarter
import qualified Data.Time.Clock
import qualified Data.Time.Clock.System
import qualified Data.Time.Clock.POSIX
import qualified Data.Time.Clock.TAI
import qualified Data.Time.LocalTime
import qualified Data.Time.Format
import qualified Data.Time.Format.Internal
import qualified Data.Time.Format.ISO8601

n1 :: (Real a, Integral b) => a -> a -> b
n1 = Data.Fixed.div'

n2 :: (Real a, Integral b) => a -> a -> (b, a)
n2 = Data.Fixed.divMod'

n3 :: Real a => a -> a -> a
n3 = Data.Fixed.mod'

n4 :: HasResolution a => Bool -> Fixed a -> String
n4 = Data.Fixed.showFixed

n5 :: Integer -> Day -> Day
n5 = Data.Time.addDays

n6 :: CalendarDiffDays -> Day -> Day
n6 = Data.Time.addGregorianDurationClip

n7 :: CalendarDiffDays -> Day -> Day
n7 = Data.Time.addGregorianDurationRollOver

n8 :: Integer -> Day -> Day
n8 = Data.Time.addGregorianMonthsClip

n9 :: Integer -> Day -> Day
n9 = Data.Time.addGregorianMonthsRollOver

n10 :: Integer -> Day -> Day
n10 = Data.Time.addGregorianYearsClip

n11 :: Integer -> Day -> Day
n11 = Data.Time.addGregorianYearsRollOver

n12 :: NominalDiffTime -> LocalTime -> LocalTime
n12 = Data.Time.addLocalTime

n13 :: NominalDiffTime -> UTCTime -> UTCTime
n13 = Data.Time.addUTCTime

n14 :: CalendarDiffDays
n14 = Data.Time.calendarDay

n15 :: CalendarDiffDays
n15 = Data.Time.calendarMonth

n16 :: CalendarDiffDays -> CalendarDiffTime
n16 = Data.Time.calendarTimeDays

n17 :: NominalDiffTime -> CalendarDiffTime
n17 = Data.Time.calendarTimeTime

n18 :: CalendarDiffDays
n18 = Data.Time.calendarWeek

n19 :: CalendarDiffDays
n19 = Data.Time.calendarYear

n20 :: Rational -> TimeOfDay
n20 = Data.Time.dayFractionToTimeOfDay

n21 :: Day -> DayOfWeek
n21 = Data.Time.dayOfWeek

n22 :: DayOfWeek -> DayOfWeek -> Int
n22 = Data.Time.dayOfWeekDiff

n23 :: Integer -> TimeOfDay -> NominalDiffTime
n23 = Data.Time.daysAndTimeOfDayToTime

n24 :: TimeLocale
n24 = Data.Time.defaultTimeLocale

n25 :: Day -> Day -> Integer
n25 = Data.Time.diffDays

n26 :: Day -> Day -> CalendarDiffDays
n26 = Data.Time.diffGregorianDurationClip

n27 :: Day -> Day -> CalendarDiffDays
n27 = Data.Time.diffGregorianDurationRollOver

n28 :: LocalTime -> LocalTime -> NominalDiffTime
n28 = Data.Time.diffLocalTime

n29 :: DiffTime -> Integer
n29 = Data.Time.diffTimeToPicoseconds

n30 :: UTCTime -> UTCTime -> NominalDiffTime
n30 = Data.Time.diffUTCTime

n31 :: DayOfWeek -> Day -> Day
n31 = Data.Time.firstDayOfWeekOnAfter

n32 :: FormatTime t => TimeLocale -> String -> t -> String
n32 = Data.Time.formatTime

n33 :: Year -> MonthOfYear -> DayOfMonth -> Day
n33 = Data.Time.fromGregorian

n34 :: Year -> MonthOfYear -> DayOfMonth -> Maybe Day
n34 = Data.Time.fromGregorianValid

n35 :: Year -> MonthOfYear -> DayOfMonth
n35 = Data.Time.gregorianMonthLength

n36 :: Int -> TimeZone
n36 = Data.Time.hoursToTimeZone

n37 :: Year -> Bool
n37 = Data.Time.isLeapYear

n38 :: Maybe String -> String
n38 = Data.Time.iso8601DateFormat

n39 :: Rational -> LocalTime -> UniversalTime
n39 = Data.Time.localTimeToUT1

n40 :: TimeZone -> LocalTime -> UTCTime
n40 = Data.Time.localTimeToUTC

n41 :: TimeZone -> TimeOfDay -> (Integer, TimeOfDay)
n41 = Data.Time.localToUTCTimeOfDay

n42 :: Int -> Int -> Pico -> Maybe TimeOfDay
n42 = Data.Time.makeTimeOfDayValid

n43 :: TimeOfDay
n43 = Data.Time.midday

n44 :: TimeOfDay
n44 = Data.Time.midnight

n45 :: Int -> TimeZone
n45 = Data.Time.minutesToTimeZone

n46 :: NominalDiffTime
n46 = Data.Time.nominalDay

n47 :: NominalDiffTime -> Pico
n47 = Data.Time.nominalDiffTimeToSeconds

n48 :: (MonadFail m, ParseTime t) => Bool -> TimeLocale -> String -> String -> m t
n48 = Data.Time.parseTimeM

n49 :: (MonadFail m, ParseTime t) => Bool -> TimeLocale -> [(String, String)] -> m t
n49 = Data.Time.parseTimeMultipleM

n50 :: ParseTime t => Bool -> TimeLocale -> String -> String -> t
n50 = Data.Time.parseTimeOrError

n51 :: DiffTime -> TimeOfDay
n51 = Data.Time.pastMidnight

n52 :: DayPeriod p => p -> [Day]
n52 = Data.Time.periodAllDays

n53 :: DayPeriod p => Day -> (p, Int)
n53 = Data.Time.periodFromDay

n54 :: DayPeriod p => p -> Int
n54 = Data.Time.periodLength

n55 :: DayPeriod p => p -> Int -> Day
n55 = Data.Time.periodToDay

n56 :: DayPeriod p => p -> Int -> Maybe Day
n56 = Data.Time.periodToDayValid

n57 :: Integer -> DiffTime
n57 = Data.Time.picosecondsToDiffTime

n58 :: ParseTime t => Bool -> TimeLocale -> String -> ReadP t
n58 = Data.Time.readPTime

n59 :: ParseTime t => Bool -> TimeLocale -> String -> ReadS t
n59 = Data.Time.readSTime

n60 :: String
n60 = Data.Time.rfc822DateFormat

n61 :: Integer -> CalendarDiffDays -> CalendarDiffDays
n61 = Data.Time.scaleCalendarDiffDays

n62 :: Integer -> CalendarDiffTime -> CalendarDiffTime
n62 = Data.Time.scaleCalendarDiffTime

n63 :: Integer -> DiffTime
n63 = Data.Time.secondsToDiffTime

n64 :: Pico -> NominalDiffTime
n64 = Data.Time.secondsToNominalDiffTime

n65 :: Day -> String
n65 = Data.Time.showGregorian

n66 :: TimeOfDay -> DiffTime
n66 = Data.Time.sinceMidnight

n67 :: TimeOfDay -> Rational
n67 = Data.Time.timeOfDayToDayFraction

n68 :: TimeOfDay -> DiffTime
n68 = Data.Time.timeOfDayToTime

n69 :: NominalDiffTime -> (Integer, TimeOfDay)
n69 = Data.Time.timeToDaysAndTimeOfDay

n70 :: DiffTime -> TimeOfDay
n70 = Data.Time.timeToTimeOfDay

n71 :: TimeZone -> String
n71 = Data.Time.timeZoneOffsetString

n72 :: Maybe Char -> TimeZone -> String
n72 = Data.Time.timeZoneOffsetString'

n73 :: Day -> (Year, MonthOfYear, DayOfMonth)
n73 = Data.Time.toGregorian

n74 :: Rational -> UniversalTime -> LocalTime
n74 = Data.Time.ut1ToLocalTime

n75 :: TimeZone
n75 = Data.Time.utc

n76 :: TimeZone -> UTCTime -> LocalTime
n76 = Data.Time.utcToLocalTime

n77 :: TimeZone -> TimeOfDay -> (Integer, TimeOfDay)
n77 = Data.Time.utcToLocalTimeOfDay

n78 :: TimeZone -> UTCTime -> ZonedTime
n78 = Data.Time.utcToZonedTime

n79 :: DayOfWeek -> Day -> [Day]
n79 = Data.Time.weekAllDays

n80 :: DayOfWeek -> Day -> Day
n80 = Data.Time.weekFirstDay

n81 :: DayOfWeek -> Day -> Day
n81 = Data.Time.weekLastDay

n82 :: ZonedTime -> UTCTime
n82 = Data.Time.zonedTimeToUTC

n83 :: Integer -> Day -> Day
n83 = Data.Time.Calendar.addDays

n84 :: CalendarDiffDays -> Day -> Day
n84 = Data.Time.Calendar.addGregorianDurationClip

n85 :: CalendarDiffDays -> Day -> Day
n85 = Data.Time.Calendar.addGregorianDurationRollOver

n86 :: Integer -> Day -> Day
n86 = Data.Time.Calendar.addGregorianMonthsClip

n87 :: Integer -> Day -> Day
n87 = Data.Time.Calendar.addGregorianMonthsRollOver

n88 :: Integer -> Day -> Day
n88 = Data.Time.Calendar.addGregorianYearsClip

n89 :: Integer -> Day -> Day
n89 = Data.Time.Calendar.addGregorianYearsRollOver

n90 :: CalendarDiffDays
n90 = Data.Time.Calendar.calendarDay

n91 :: CalendarDiffDays
n91 = Data.Time.Calendar.calendarMonth

n92 :: CalendarDiffDays
n92 = Data.Time.Calendar.calendarWeek

n93 :: CalendarDiffDays
n93 = Data.Time.Calendar.calendarYear

n94 :: Day -> DayOfWeek
n94 = Data.Time.Calendar.dayOfWeek

n95 :: DayOfWeek -> DayOfWeek -> Int
n95 = Data.Time.Calendar.dayOfWeekDiff

n96 :: Day -> Day -> Integer
n96 = Data.Time.Calendar.diffDays

n97 :: Day -> Day -> CalendarDiffDays
n97 = Data.Time.Calendar.diffGregorianDurationClip

n98 :: Day -> Day -> CalendarDiffDays
n98 = Data.Time.Calendar.diffGregorianDurationRollOver

n99 :: DayOfWeek -> Day -> Day
n99 = Data.Time.Calendar.firstDayOfWeekOnAfter

n100 :: Year -> MonthOfYear -> DayOfMonth -> Day
n100 = Data.Time.Calendar.fromGregorian

n101 :: Year -> MonthOfYear -> DayOfMonth -> Maybe Day
n101 = Data.Time.Calendar.fromGregorianValid

n102 :: Year -> MonthOfYear -> DayOfMonth
n102 = Data.Time.Calendar.gregorianMonthLength

n103 :: Year -> Bool
n103 = Data.Time.Calendar.isLeapYear

n104 :: DayPeriod p => p -> [Day]
n104 = Data.Time.Calendar.periodAllDays

n105 :: DayPeriod p => Day -> (p, Int)
n105 = Data.Time.Calendar.periodFromDay

n106 :: DayPeriod p => p -> Int
n106 = Data.Time.Calendar.periodLength

n107 :: DayPeriod p => p -> Int -> Day
n107 = Data.Time.Calendar.periodToDay

n108 :: DayPeriod p => p -> Int -> Maybe Day
n108 = Data.Time.Calendar.periodToDayValid

n109 :: Integer -> CalendarDiffDays -> CalendarDiffDays
n109 = Data.Time.Calendar.scaleCalendarDiffDays

n110 :: Day -> String
n110 = Data.Time.Calendar.showGregorian

n111 :: Day -> (Year, MonthOfYear, DayOfMonth)
n111 = Data.Time.Calendar.toGregorian

n112 :: DayOfWeek -> Day -> [Day]
n112 = Data.Time.Calendar.weekAllDays

n113 :: DayOfWeek -> Day -> Day
n113 = Data.Time.Calendar.weekFirstDay

n114 :: DayOfWeek -> Day -> Day
n114 = Data.Time.Calendar.weekLastDay

n115 :: Bool -> DayOfYear -> (MonthOfYear, DayOfMonth)
n115 = Data.Time.Calendar.MonthDay.dayOfYearToMonthAndDay

n116 :: Bool -> MonthOfYear -> DayOfMonth -> DayOfYear
n116 = Data.Time.Calendar.MonthDay.monthAndDayToDayOfYear

n117 :: Bool -> MonthOfYear -> DayOfMonth -> Maybe DayOfYear
n117 = Data.Time.Calendar.MonthDay.monthAndDayToDayOfYearValid

n118 :: Bool -> MonthOfYear -> DayOfMonth
n118 = Data.Time.Calendar.MonthDay.monthLength

n119 :: Year -> WeekOfYear -> Int -> Day
n119 = Data.Time.Calendar.OrdinalDate.fromMondayStartWeek

n120 :: Year -> WeekOfYear -> Int -> Maybe Day
n120 = Data.Time.Calendar.OrdinalDate.fromMondayStartWeekValid

n121 :: Year -> DayOfYear -> Day
n121 = Data.Time.Calendar.OrdinalDate.fromOrdinalDate

n122 :: Year -> DayOfYear -> Maybe Day
n122 = Data.Time.Calendar.OrdinalDate.fromOrdinalDateValid

n123 :: Year -> WeekOfYear -> Int -> Day
n123 = Data.Time.Calendar.OrdinalDate.fromSundayStartWeek

n124 :: Year -> WeekOfYear -> Int -> Maybe Day
n124 = Data.Time.Calendar.OrdinalDate.fromSundayStartWeekValid

n125 :: Year -> Bool
n125 = Data.Time.Calendar.OrdinalDate.isLeapYear

n126 :: Day -> (WeekOfYear, Int)
n126 = Data.Time.Calendar.OrdinalDate.mondayStartWeek

n127 :: Day -> String
n127 = Data.Time.Calendar.OrdinalDate.showOrdinalDate

n128 :: Day -> (WeekOfYear, Int)
n128 = Data.Time.Calendar.OrdinalDate.sundayStartWeek

n129 :: Day -> (Year, DayOfYear)
n129 = Data.Time.Calendar.OrdinalDate.toOrdinalDate

n130 :: FirstWeekType -> DayOfWeek -> Year -> WeekOfYear -> DayOfWeek -> Day
n130 = Data.Time.Calendar.WeekDate.fromWeekCalendar

n131 :: FirstWeekType -> DayOfWeek -> Year -> WeekOfYear -> DayOfWeek -> Maybe Day
n131 = Data.Time.Calendar.WeekDate.fromWeekCalendarValid

n132 :: Year -> WeekOfYear -> Int -> Day
n132 = Data.Time.Calendar.WeekDate.fromWeekDate

n133 :: Year -> WeekOfYear -> Int -> Maybe Day
n133 = Data.Time.Calendar.WeekDate.fromWeekDateValid

n134 :: Day -> String
n134 = Data.Time.Calendar.WeekDate.showWeekDate

n135 :: FirstWeekType -> DayOfWeek -> Day -> (Year, WeekOfYear, DayOfWeek)
n135 = Data.Time.Calendar.WeekDate.toWeekCalendar

n136 :: Day -> (Year, WeekOfYear, Int)
n136 = Data.Time.Calendar.WeekDate.toWeekDate

n137 :: Day -> DayOfWeek
n137 = Data.Time.Calendar.WeekDate.dayOfWeek

n138 :: CalendarDiffDays -> Day -> Day
n138 = Data.Time.Calendar.Julian.addJulianDurationClip

n139 :: CalendarDiffDays -> Day -> Day
n139 = Data.Time.Calendar.Julian.addJulianDurationRollOver

n140 :: Integer -> Day -> Day
n140 = Data.Time.Calendar.Julian.addJulianMonthsClip

n141 :: Integer -> Day -> Day
n141 = Data.Time.Calendar.Julian.addJulianMonthsRollOver

n142 :: Integer -> Day -> Day
n142 = Data.Time.Calendar.Julian.addJulianYearsClip

n143 :: Integer -> Day -> Day
n143 = Data.Time.Calendar.Julian.addJulianYearsRollOver

n144 :: Day -> Day -> CalendarDiffDays
n144 = Data.Time.Calendar.Julian.diffJulianDurationClip

n145 :: Day -> Day -> CalendarDiffDays
n145 = Data.Time.Calendar.Julian.diffJulianDurationRollOver

n146 :: Year -> MonthOfYear -> DayOfMonth -> Day
n146 = Data.Time.Calendar.Julian.fromJulian

n147 :: Year -> MonthOfYear -> DayOfMonth -> Maybe Day
n147 = Data.Time.Calendar.Julian.fromJulianValid

n148 :: Year -> MonthOfYear -> DayOfMonth
n148 = Data.Time.Calendar.Julian.julianMonthLength

n149 :: Day -> String
n149 = Data.Time.Calendar.Julian.showJulian

n150 :: Day -> (Year, MonthOfYear, DayOfMonth)
n150 = Data.Time.Calendar.Julian.toJulian

n151 :: Year -> DayOfYear -> Day
n151 = Data.Time.Calendar.Julian.fromJulianYearAndDay

n152 :: Year -> DayOfYear -> Maybe Day
n152 = Data.Time.Calendar.Julian.fromJulianYearAndDayValid

n153 :: Year -> Bool
n153 = Data.Time.Calendar.Julian.isJulianLeapYear

n154 :: Day -> String
n154 = Data.Time.Calendar.Julian.showJulianYearAndDay

n155 :: Day -> (Year, DayOfYear)
n155 = Data.Time.Calendar.Julian.toJulianYearAndDay

n156 :: Year -> Day
n156 = Data.Time.Calendar.Easter.gregorianEaster

n157 :: Year -> Day
n157 = Data.Time.Calendar.Easter.gregorianPaschalMoon

n158 :: Year -> Day
n158 = Data.Time.Calendar.Easter.orthodoxEaster

n159 :: Year -> Day
n159 = Data.Time.Calendar.Easter.orthodoxPaschalMoon

n160 :: Day -> Day
n160 = Data.Time.Calendar.Easter.sundayAfter

n161 :: Integer -> Month -> Month
n161 = Data.Time.Calendar.Month.addMonths

n162 :: Month -> Month -> Integer
n162 = Data.Time.Calendar.Month.diffMonths

n163 :: Month -> DayOfMonth -> Maybe Day
n163 = Data.Time.Calendar.Month.fromMonthDayValid

n164 :: Year -> MonthOfYear -> Maybe Month
n164 = Data.Time.Calendar.Month.fromYearMonthValid

n165 :: Integer -> Quarter -> Quarter
n165 = Data.Time.Calendar.Quarter.addQuarters

n166 :: Day -> Quarter
n166 = Data.Time.Calendar.Quarter.dayQuarter

n167 :: Quarter -> Quarter -> Integer
n167 = Data.Time.Calendar.Quarter.diffQuarters

n168 :: MonthOfYear -> QuarterOfYear
n168 = Data.Time.Calendar.Quarter.monthOfYearQuarter

n169 :: Month -> Quarter
n169 = Data.Time.Calendar.Quarter.monthQuarter

n170 :: NominalDiffTime -> UTCTime -> UTCTime
n170 = Data.Time.Clock.addUTCTime

n171 :: DiffTime -> Integer
n171 = Data.Time.Clock.diffTimeToPicoseconds

n172 :: UTCTime -> UTCTime -> NominalDiffTime
n172 = Data.Time.Clock.diffUTCTime

n173 :: NominalDiffTime
n173 = Data.Time.Clock.nominalDay

n174 :: NominalDiffTime -> Pico
n174 = Data.Time.Clock.nominalDiffTimeToSeconds

n175 :: Integer -> DiffTime
n175 = Data.Time.Clock.picosecondsToDiffTime

n176 :: Integer -> DiffTime
n176 = Data.Time.Clock.secondsToDiffTime

n177 :: Pico -> NominalDiffTime
n177 = Data.Time.Clock.secondsToNominalDiffTime

n178 :: Day
n178 = Data.Time.Clock.System.systemEpochDay

n179 :: SystemTime -> AbsoluteTime
n179 = Data.Time.Clock.System.systemToTAITime

n180 :: SystemTime -> UTCTime
n180 = Data.Time.Clock.System.systemToUTCTime

n181 :: SystemTime -> SystemTime
n181 = Data.Time.Clock.System.truncateSystemTimeLeapSecond

n182 :: UTCTime -> SystemTime
n182 = Data.Time.Clock.System.utcToSystemTime

n183 :: POSIXTime -> UTCTime
n183 = Data.Time.Clock.POSIX.posixSecondsToUTCTime

n184 :: SystemTime -> POSIXTime
n184 = Data.Time.Clock.POSIX.systemToPOSIXTime

n185 :: UTCTime -> POSIXTime
n185 = Data.Time.Clock.POSIX.utcTimeToPOSIXSeconds

n186 :: NominalDiffTime
n186 = Data.Time.Clock.POSIX.posixDayLength

n187 :: LeapSecondMap -> AbsoluteTime -> Maybe UTCTime
n187 = Data.Time.Clock.TAI.taiToUTCTime

n188 :: LeapSecondMap -> Day -> Maybe DiffTime
n188 = Data.Time.Clock.TAI.utcDayLength

n189 :: LeapSecondMap -> UTCTime -> Maybe AbsoluteTime
n189 = Data.Time.Clock.TAI.utcToTAITime

n190 :: DiffTime -> AbsoluteTime -> AbsoluteTime
n190 = Data.Time.Clock.TAI.addAbsoluteTime

n191 :: AbsoluteTime -> AbsoluteTime -> DiffTime
n191 = Data.Time.Clock.TAI.diffAbsoluteTime

n192 :: AbsoluteTime
n192 = Data.Time.Clock.TAI.taiEpoch

n193 :: Day -> AbsoluteTime
n193 = Data.Time.Clock.TAI.taiNominalDayStart

n194 :: NominalDiffTime -> LocalTime -> LocalTime
n194 = Data.Time.LocalTime.addLocalTime

n195 :: CalendarDiffDays -> CalendarDiffTime
n195 = Data.Time.LocalTime.calendarTimeDays

n196 :: NominalDiffTime -> CalendarDiffTime
n196 = Data.Time.LocalTime.calendarTimeTime

n197 :: Rational -> TimeOfDay
n197 = Data.Time.LocalTime.dayFractionToTimeOfDay

n198 :: Integer -> TimeOfDay -> NominalDiffTime
n198 = Data.Time.LocalTime.daysAndTimeOfDayToTime

n199 :: LocalTime -> LocalTime -> NominalDiffTime
n199 = Data.Time.LocalTime.diffLocalTime

n200 :: Int -> TimeZone
n200 = Data.Time.LocalTime.hoursToTimeZone

n201 :: Rational -> LocalTime -> UniversalTime
n201 = Data.Time.LocalTime.localTimeToUT1

n202 :: TimeZone -> LocalTime -> UTCTime
n202 = Data.Time.LocalTime.localTimeToUTC

n203 :: TimeZone -> TimeOfDay -> (Integer, TimeOfDay)
n203 = Data.Time.LocalTime.localToUTCTimeOfDay

n204 :: Int -> Int -> Pico -> Maybe TimeOfDay
n204 = Data.Time.LocalTime.makeTimeOfDayValid

n205 :: TimeOfDay
n205 = Data.Time.LocalTime.midday

n206 :: TimeOfDay
n206 = Data.Time.LocalTime.midnight

n207 :: Int -> TimeZone
n207 = Data.Time.LocalTime.minutesToTimeZone

n208 :: DiffTime -> TimeOfDay
n208 = Data.Time.LocalTime.pastMidnight

n209 :: Integer -> CalendarDiffTime -> CalendarDiffTime
n209 = Data.Time.LocalTime.scaleCalendarDiffTime

n210 :: TimeOfDay -> DiffTime
n210 = Data.Time.LocalTime.sinceMidnight

n211 :: TimeOfDay -> Rational
n211 = Data.Time.LocalTime.timeOfDayToDayFraction

n212 :: TimeOfDay -> DiffTime
n212 = Data.Time.LocalTime.timeOfDayToTime

n213 :: NominalDiffTime -> (Integer, TimeOfDay)
n213 = Data.Time.LocalTime.timeToDaysAndTimeOfDay

n214 :: DiffTime -> TimeOfDay
n214 = Data.Time.LocalTime.timeToTimeOfDay

n215 :: TimeZone -> String
n215 = Data.Time.LocalTime.timeZoneOffsetString

n216 :: Maybe Char -> TimeZone -> String
n216 = Data.Time.LocalTime.timeZoneOffsetString'

n217 :: Rational -> UniversalTime -> LocalTime
n217 = Data.Time.LocalTime.ut1ToLocalTime

n218 :: TimeZone
n218 = Data.Time.LocalTime.utc

n219 :: TimeZone -> UTCTime -> LocalTime
n219 = Data.Time.LocalTime.utcToLocalTime

n220 :: TimeZone -> TimeOfDay -> (Integer, TimeOfDay)
n220 = Data.Time.LocalTime.utcToLocalTimeOfDay

n221 :: TimeZone -> UTCTime -> ZonedTime
n221 = Data.Time.LocalTime.utcToZonedTime

n222 :: ZonedTime -> UTCTime
n222 = Data.Time.LocalTime.zonedTimeToUTC

n223 :: TimeLocale
n223 = Data.Time.Format.defaultTimeLocale

n224 :: FormatTime t => TimeLocale -> String -> t -> String
n224 = Data.Time.Format.formatTime

n225 :: Maybe String -> String
n225 = Data.Time.Format.iso8601DateFormat

n226 :: (MonadFail m, ParseTime t) => Bool -> TimeLocale -> String -> String -> m t
n226 = Data.Time.Format.parseTimeM

n227 :: (MonadFail m, ParseTime t) => Bool -> TimeLocale -> [(String, String)] -> m t
n227 = Data.Time.Format.parseTimeMultipleM

n228 :: ParseTime t => Bool -> TimeLocale -> String -> String -> t
n228 = Data.Time.Format.parseTimeOrError

n229 :: ParseTime t => Bool -> TimeLocale -> String -> ReadP t
n229 = Data.Time.Format.readPTime

n230 :: ParseTime t => Bool -> TimeLocale -> String -> ReadS t
n230 = Data.Time.Format.readSTime

n231 :: String
n231 = Data.Time.Format.rfc822DateFormat

n232 :: TimeLocale -> Maybe ParseNumericPadding -> Char -> ReadP String
n232 = Data.Time.Format.Internal.durationParseTimeSpecifier

n233 :: Bool -> Bool -> Int -> Char -> (TimeLocale -> PadOption -> t -> String) -> FormatOptions -> t -> String
n233 = Data.Time.Format.Internal.formatGeneral

n234 :: ShowPadded i => Bool -> Int -> Char -> (t -> i) -> FormatOptions -> t -> String
n234 = Data.Time.Format.Internal.formatNumber

n235 :: Int -> (t -> Integer) -> FormatOptions -> t -> String
n235 = Data.Time.Format.Internal.formatNumberStd

n236 :: (TimeLocale -> t -> String) -> FormatOptions -> t -> String
n236 = Data.Time.Format.Internal.formatString

n237 :: FormatTime t => TimeLocale -> String -> t -> String
n237 = Data.Time.Format.Internal.formatTime

n238 :: ParseTime t => Proxy t -> TimeLocale -> String -> ReadP [(Char, String)]
n238 = Data.Time.Format.Internal.parseSpecifiers

n239 :: (Real a, Integral b) => a -> a -> b
n239 = Data.Time.Format.Internal.quotBy

n240 :: Real a => a -> a -> a
n240 = Data.Time.Format.Internal.remBy

n241 :: HasResolution a => PadOption -> PadOption -> Fixed a -> String
n241 = Data.Time.Format.Internal.showPaddedFixed

n242 :: HasResolution a => PadOption -> Fixed a -> String
n242 = Data.Time.Format.Internal.showPaddedFixedFraction

n243 :: TimeLocale -> Maybe ParseNumericPadding -> Char -> ReadP String
n243 = Data.Time.Format.Internal.timeParseTimeSpecifier

n244 :: TimeLocale -> Char -> Maybe String
n244 = Data.Time.Format.Internal.timeSubstituteTimeSpecifier

n245 :: FormatExtension -> Format CalendarDiffDays
n245 = Data.Time.Format.ISO8601.alternativeDurationDaysFormat

n246 :: FormatExtension -> Format CalendarDiffTime
n246 = Data.Time.Format.ISO8601.alternativeDurationTimeFormat

n247 :: FormatExtension -> Format Day
n247 = Data.Time.Format.ISO8601.calendarFormat

n248 :: Format Integer
n248 = Data.Time.Format.ISO8601.centuryFormat

n249 :: Format Day -> Format time -> Format (Day, time)
n249 = Data.Time.Format.ISO8601.dayAndTimeFormat

n250 :: Format CalendarDiffDays
n250 = Data.Time.Format.ISO8601.durationDaysFormat

n251 :: Format CalendarDiffTime
n251 = Data.Time.Format.ISO8601.durationTimeFormat

n252 :: Int -> FormatExtension -> Format Day
n252 = Data.Time.Format.ISO8601.expandedCalendarFormat

n253 :: Int -> Format Integer
n253 = Data.Time.Format.ISO8601.expandedCenturyFormat

n254 :: Int -> FormatExtension -> Format Day
n254 = Data.Time.Format.ISO8601.expandedOrdinalDateFormat

n255 :: Int -> FormatExtension -> Format Day
n255 = Data.Time.Format.ISO8601.expandedWeekDateFormat

n256 :: Int -> Format Integer
n256 = Data.Time.Format.ISO8601.expandedYearFormat

n257 :: Int -> Format (Integer, Int)
n257 = Data.Time.Format.ISO8601.expandedYearMonthFormat

n258 :: Int -> FormatExtension -> Format (Integer, Int)
n258 = Data.Time.Format.ISO8601.expandedYearWeekFormat

n259 :: (FormatExtension -> Format t) -> ReadP t
n259 = Data.Time.Format.ISO8601.formatReadPExtension

n260 :: Format TimeOfDay
n260 = Data.Time.Format.ISO8601.hourFormat

n261 :: FormatExtension -> Format TimeOfDay
n261 = Data.Time.Format.ISO8601.hourMinuteFormat

n262 :: Format a -> Format b -> Format (a, b)
n262 = Data.Time.Format.ISO8601.intervalFormat

n263 :: (MonadFail m, ISO8601 t) => String -> m t
n263 = Data.Time.Format.ISO8601.iso8601ParseM

n264 :: ISO8601 t => t -> String
n264 = Data.Time.Format.ISO8601.iso8601Show

n265 :: Int -> Int -> Pico -> Maybe TimeOfDay
n265 = Data.Time.Format.ISO8601.isoMakeTimeOfDayValid

n266 :: Format Day -> Format TimeOfDay -> Format LocalTime
n266 = Data.Time.Format.ISO8601.localTimeFormat

n267 :: FormatExtension -> Format Day
n267 = Data.Time.Format.ISO8601.ordinalDateFormat

n268 :: MonadFail m => (FormatExtension -> Format t) -> String -> m t
n268 = Data.Time.Format.ISO8601.parseFormatExtension

n269 :: Format a -> Format b -> Format (Int, a, b)
n269 = Data.Time.Format.ISO8601.recurringIntervalFormat

n270 :: Format t -> FormatExtension -> Format (t, TimeZone)
n270 = Data.Time.Format.ISO8601.timeAndOffsetFormat

n271 :: FormatExtension -> Format (TimeOfDay, TimeZone)
n271 = Data.Time.Format.ISO8601.timeOfDayAndOffsetFormat

n272 :: FormatExtension -> Format TimeOfDay
n272 = Data.Time.Format.ISO8601.timeOfDayFormat

n273 :: FormatExtension -> Format TimeZone
n273 = Data.Time.Format.ISO8601.timeOffsetFormat

n274 :: Format Day -> Format TimeOfDay -> Format UTCTime
n274 = Data.Time.Format.ISO8601.utcTimeFormat

n275 :: FormatExtension -> Format Day
n275 = Data.Time.Format.ISO8601.weekDateFormat

n276 :: Format t -> Format t
n276 = Data.Time.Format.ISO8601.withTimeDesignator

n277 :: Format t -> Format t
n277 = Data.Time.Format.ISO8601.withUTCDesignator

n278 :: Format Integer
n278 = Data.Time.Format.ISO8601.yearFormat

n279 :: Format (Integer, Int)
n279 = Data.Time.Format.ISO8601.yearMonthFormat

n280 :: FormatExtension -> Format (Integer, Int)
n280 = Data.Time.Format.ISO8601.yearWeekFormat

n281 :: Format Day -> Format TimeOfDay -> FormatExtension -> Format ZonedTime
n281 = Data.Time.Format.ISO8601.zonedTimeFormat

n282 :: MonadFail m => Format t -> String -> m t
n282 = Data.Time.Format.ISO8601.formatParseM

n283 :: Format t -> t -> String
n283 = Data.Time.Format.ISO8601.formatShow

main :: IO ()
main = putStrLn "ok"
