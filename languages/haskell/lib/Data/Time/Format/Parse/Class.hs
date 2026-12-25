-- Made from lib/Data/Time/Format/Parse/Class.hs of time-1.12.2 by
-- scripts/import-time.sh and scripts/time.patch (ADR 0202). Do not edit.
--

{-# LANGUAGE Safe #-}

module Data.Time.Format.Parse.Class (
    ParseNumericPadding (..),
    ParseTime (..),
    parseSpecifiers,
    timeSubstituteTimeSpecifier,
    timeParseTimeSpecifier,
    durationParseTimeSpecifier,
) where

import Data.Char
import Data.Maybe
import Data.Proxy
import Data.Time.Format.Locale
import Text.ParserCombinators.ReadP

data ParseNumericPadding
    = NoPadding
    | SpacePadding
    | ZeroPadding

class ParseTime t where
    substituteTimeSpecifier :: Proxy t -> TimeLocale -> Char -> Maybe String
    substituteTimeSpecifier _ _ _ = Nothing

    parseTimeSpecifier :: Proxy t -> TimeLocale -> Maybe ParseNumericPadding -> Char -> ReadP String

    buildTime ::
        TimeLocale ->
        [(Char, String)] ->
        Maybe t

charCI :: Char -> ReadP Char
charCI c = satisfy (\x -> toUpper c == toUpper x)

stringCI :: String -> ReadP String
stringCI this = do
    let
        scan [] _ = return this
        scan (x : xs) (y : ys)
            | toUpper x == toUpper y = do
                _ <- get
                scan xs ys
        scan _ _ = pfail
    s <- look
    scan this s

parseSpecifiers :: ParseTime t => Proxy t -> TimeLocale -> String -> ReadP [(Char, String)]
parseSpecifiers pt locale = let
    parse :: String -> ReadP [(Char, String)]
    parse [] = return []
    parse ('%' : cs) = parse1 cs
    parse (c : cs) | isSpace c = do
        _ <- satisfy isSpace
        case cs of
            (c' : _) | isSpace c' -> return ()
            _ -> skipSpaces
        parse cs
    parse (c : cs) = do
        _ <- charCI c
        parse cs
    parse1 :: String -> ReadP [(Char, String)]
    parse1 ('-' : cs) = parse2 (Just NoPadding) cs
    parse1 ('_' : cs) = parse2 (Just SpacePadding) cs
    parse1 ('0' : cs) = parse2 (Just ZeroPadding) cs
    parse1 cs = parse2 Nothing cs
    parse2 :: Maybe ParseNumericPadding -> String -> ReadP [(Char, String)]
    parse2 mpad ('E' : cs) = parse3 mpad True cs
    parse2 mpad cs = parse3 mpad False cs
    parse3 :: Maybe ParseNumericPadding -> Bool -> String -> ReadP [(Char, String)]
    parse3 _ _ ('%' : cs) = do
        _ <- char '%'
        parse cs
    parse3 _ _ (c : cs) | Just s <- substituteTimeSpecifier pt locale c = parse $ s ++ cs
    parse3 mpad _alt (c : cs) = do
        str <- parseTimeSpecifier pt locale mpad c
        specs <- parse cs
        return $ (c, str) : specs
    parse3 _ _ [] = return []
    in parse

data PaddingSide
    = PrePadding
    | PostPadding

allowEmptyParser :: Bool -> ReadP String
allowEmptyParser False = many1 (satisfy isDigit)
allowEmptyParser True = many (satisfy isDigit)

parsePaddedDigits :: PaddingSide -> ParseNumericPadding -> Bool -> Int -> ReadP String
parsePaddedDigits _ ZeroPadding _ n = count n (satisfy isDigit)
parsePaddedDigits PrePadding SpacePadding allowEmpty _n = skipSpaces >> allowEmptyParser allowEmpty
parsePaddedDigits PostPadding SpacePadding allowEmpty _n = do
    r <- allowEmptyParser allowEmpty
    skipSpaces
    return r
parsePaddedDigits _ NoPadding False _n = many1 (satisfy isDigit)
parsePaddedDigits _ NoPadding True _n = many (satisfy isDigit)

parsePaddedSignedDigits :: ParseNumericPadding -> Int -> ReadP String
parsePaddedSignedDigits pad n = do
    sign <- option "" $ char '-' >> return "-"
    digits <- parsePaddedDigits PrePadding pad False n
    return $ sign ++ digits

parseSignedDecimal :: ReadP String
parseSignedDecimal = do
    sign <- option "" $ char '-' >> return "-"
    skipSpaces
    digits <- many1 $ satisfy isDigit
    decimaldigits <-
        option "" $ do
            _ <- char '.'
            dd <- many $ satisfy isDigit
            return $ '.' : dd
    return $ sign ++ digits ++ decimaldigits

timeParseTimeSpecifier :: TimeLocale -> Maybe ParseNumericPadding -> Char -> ReadP String
timeParseTimeSpecifier l mpad c = let
    digits' ps pad = parsePaddedDigits ps (fromMaybe pad mpad)
    digits pad = digits' PrePadding pad False
    oneOf = choice . map stringCI
    numericTZ = do
        s <- choice [char '+', char '-']
        h <- parsePaddedDigits PrePadding ZeroPadding False 2
        optional (char ':')
        m <- parsePaddedDigits PrePadding ZeroPadding False 2
        return (s : h ++ m)
    allowNegative :: ReadP String -> ReadP String
    allowNegative p = (char '-' >> fmap ('-' :) p) <++ p
    in case c of
        'C' -> allowNegative $ digits SpacePadding 2
        'f' -> allowNegative $ digits SpacePadding 2
        'Y' -> allowNegative $ digits SpacePadding 4
        'G' -> allowNegative $ digits SpacePadding 4
        'y' -> digits ZeroPadding 2
        'g' -> digits ZeroPadding 2
        'B' -> oneOf (map fst (months l))
        'b' -> oneOf (map snd (months l))
        'm' -> digits ZeroPadding 2
        'd' -> digits ZeroPadding 2
        'e' -> digits SpacePadding 2
        'V' -> digits ZeroPadding 2
        'U' -> digits ZeroPadding 2
        'W' -> digits ZeroPadding 2
        'u' -> oneOf $ map (: []) ['1' .. '7']
        'a' -> oneOf (map snd (wDays l))
        'A' -> oneOf (map fst (wDays l))
        'w' -> oneOf $ map (: []) ['0' .. '6']
        'j' -> digits ZeroPadding 3
        'P' ->
            oneOf
                ( let
                    (am, pm) = amPm l
                    in [am, pm]
                )
        'p' ->
            oneOf
                ( let
                    (am, pm) = amPm l
                    in [am, pm]
                )
        'H' -> digits ZeroPadding 2
        'k' -> digits SpacePadding 2
        'I' -> digits ZeroPadding 2
        'l' -> digits SpacePadding 2
        'M' -> digits ZeroPadding 2
        'S' -> digits ZeroPadding 2
        'q' -> digits' PostPadding ZeroPadding True 12
        'Q' -> (char '.' >> digits' PostPadding NoPadding True 12) <++ return ""
        'z' -> numericTZ
        'Z' -> munch1 isAlpha <++ numericTZ
        's' -> (char '-' >> fmap ('-' :) (munch1 isDigit)) <++ munch1 isDigit
        _ -> fail $ "Unknown format character: " ++ show c

timeSubstituteTimeSpecifier :: TimeLocale -> Char -> Maybe String
timeSubstituteTimeSpecifier l 'c' = Just $ dateTimeFmt l
timeSubstituteTimeSpecifier _ 'R' = Just "%H:%M"
timeSubstituteTimeSpecifier _ 'T' = Just "%H:%M:%S"
timeSubstituteTimeSpecifier l 'X' = Just $ timeFmt l
timeSubstituteTimeSpecifier l 'r' = Just $ time12Fmt l
timeSubstituteTimeSpecifier _ 'D' = Just "%m/%d/%y"
timeSubstituteTimeSpecifier _ 'F' = Just "%Y-%m-%d"
timeSubstituteTimeSpecifier l 'x' = Just $ dateFmt l
timeSubstituteTimeSpecifier _ 'h' = Just "%b"
timeSubstituteTimeSpecifier _ _ = Nothing

durationParseTimeSpecifier :: TimeLocale -> Maybe ParseNumericPadding -> Char -> ReadP String
durationParseTimeSpecifier _ mpad c = let
    padopt = parsePaddedSignedDigits $ fromMaybe NoPadding mpad
    in case c of
        'y' -> padopt 1
        'b' -> padopt 1
        'B' -> padopt 2
        'w' -> padopt 1
        'd' -> padopt 1
        'D' -> padopt 1
        'h' -> padopt 1
        'H' -> padopt 2
        'm' -> padopt 1
        'M' -> padopt 2
        's' -> parseSignedDecimal
        'S' -> parseSignedDecimal
        _ -> fail $ "Unknown format character: " ++ show c
