-- Builders of byte strings (ADR 0049, ADR 0101, ADR 0198); see
-- Data.ByteString.Builder.Internal.
module Data.ByteString.Builder
  ( Builder
  , toLazyByteString
  , hPutBuilder
  , writeFile
  , byteString
  , lazyByteString
  , shortByteString
  , int8
  , word8
  , int16LE
  , int16BE
  , int32LE
  , int32BE
  , int64LE
  , int64BE
  , word16LE
  , word16BE
  , word32LE
  , word32BE
  , word64LE
  , word64BE
  , floatLE
  , floatBE
  , doubleLE
  , doubleBE
  , char7
  , string7
  , char8
  , string8
  , charUtf8
  , stringUtf8
  , int8Dec
  , int16Dec
  , int32Dec
  , int64Dec
  , intDec
  , word8Dec
  , word16Dec
  , word32Dec
  , word64Dec
  , wordDec
  , integerDec
  , floatDec
  , doubleDec
  , formatFloat
  , formatDouble
  , FloatFormat
  , standard
  , standardDefaultPrecision
  , scientific
  , generic
  , word8Hex
  , word16Hex
  , word32Hex
  , word64Hex
  , wordHex
  , int8HexFixed
  , int16HexFixed
  , int32HexFixed
  , int64HexFixed
  , word8HexFixed
  , word16HexFixed
  , word32HexFixed
  , word64HexFixed
  , floatHexFixed
  , doubleHexFixed
  , byteStringHex
  , lazyByteStringHex
  ) where

import Prelude hiding (writeFile)
import qualified Data.ByteString as B
import Data.ByteString.Builder.Internal
import qualified Data.ByteString.Lazy as L
import Data.ByteString.Lazy.Internal (foldrChunks)
import qualified Data.ByteString.Short as Short
import Data.Bits (shiftR, (.&.), (.|.))
import Data.Int (Int16, Int32, Int64, Int8)
import Data.Word (Word16, Word32, Word64, Word8)
import GHC.Float (castDoubleToWord64, castFloatToWord32, floatToDigits, roundTo)
import System.IO (Handle)

prim'word8ToInt :: Word8 -> Int
prim'word16ToInt :: Word16 -> Int
prim'word32ToInt :: Word32 -> Int
prim'word64ToInt :: Word64 -> Int

hPutBuilder :: Handle -> Builder -> IO ()
hPutBuilder h b = L.hPut h (toLazyByteString b)

writeFile :: FilePath -> Builder -> IO ()
writeFile path b = L.writeFile path (toLazyByteString b)

lazyByteString :: L.ByteString -> Builder
lazyByteString = foldrChunks (\b rest -> byteString b <> rest) mempty

shortByteString :: Short.ShortByteString -> Builder
shortByteString b = byteStringCopy (Short.fromShort b)

word8 :: Word8 -> Builder
word8 w = BByte (prim'word8ToInt w)

int8 :: Int8 -> Builder
int8 n = BByte (fromIntegral n)

int16LE :: Int16 -> Builder
int16LE x = BSmall 2 (littleEndian 2 (fromIntegral x))

int16BE :: Int16 -> Builder
int16BE x = BWord16BE (fromIntegral x)

int32LE :: Int32 -> Builder
int32LE x = BSmall 4 (littleEndian 4 (fromIntegral x))

int32BE :: Int32 -> Builder
int32BE x = BWord32BE (fromIntegral x)

int64LE :: Int64 -> Builder
int64LE x = BSmall 8 (littleEndian 8 (fromIntegral x))

int64BE :: Int64 -> Builder
int64BE x = BWord64BE (fromIntegral x)

word16LE :: Word16 -> Builder
word16LE x = BSmall 2 (littleEndian 2 (prim'word16ToInt x))

word16BE :: Word16 -> Builder
word16BE x = BWord16BE (prim'word16ToInt x)

word32LE :: Word32 -> Builder
word32LE x = BSmall 4 (littleEndian 4 (prim'word32ToInt x))

word32BE :: Word32 -> Builder
word32BE x = BWord32BE (prim'word32ToInt x)

word64LE :: Word64 -> Builder
word64LE x = BSmall 8 (littleEndian 8 (prim'word64ToInt x))

word64BE :: Word64 -> Builder
word64BE x = BWord64BE (prim'word64ToInt x)

-- The low `n` bytes of the number, the lowest first.
littleEndian :: Int -> Int -> [Int]
littleEndian n x = if n <= 0 then [] else (x .&. 255) : littleEndian (n - 1) (shiftR x 8)

floatLE, floatBE :: Float -> Builder
floatLE x = word32LE (castFloatToWord32 x)
floatBE x = word32BE (castFloatToWord32 x)

doubleLE, doubleBE :: Double -> Builder
doubleLE x = word64LE (castDoubleToWord64 x)
doubleBE x = word64BE (castDoubleToWord64 x)

char7, char8 :: Char -> Builder
char7 c = BByte (prim'ord c .&. 127)
char8 c = BByte (prim'ord c .&. 255)

string7, string8 :: String -> Builder
string7 = foldr (\c rest -> char7 c <> rest) mempty
string8 = foldr (\c rest -> char8 c <> rest) mempty

-- ASCII characters, which need the free space of the first number.
ascii :: Int -> String -> Builder
ascii bound s = BSmall bound (map prim'ord s)

int8Dec :: Int8 -> Builder
int8Dec x = ascii 4 (show x)

int16Dec :: Int16 -> Builder
int16Dec x = ascii 6 (show x)

int32Dec :: Int32 -> Builder
int32Dec x = ascii 11 (show x)

int64Dec :: Int64 -> Builder
int64Dec x = ascii 20 (show x)

intDec :: Int -> Builder
intDec x = ascii 20 (show x)

word8Dec :: Word8 -> Builder
word8Dec x = ascii 3 (show x)

word16Dec :: Word16 -> Builder
word16Dec x = ascii 5 (show x)

word32Dec :: Word32 -> Builder
word32Dec x = ascii 10 (show x)

word64Dec :: Word64 -> Builder
word64Dec x = ascii 20 (show x)

wordDec :: Word -> Builder
wordDec x = ascii 20 (show x)

-- The digits are written in groups of 18, the first of which may be shorter.
integerDec :: Integer -> Builder
integerDec i
  | i >= toInteger (minBound :: Int) && i <= toInteger (maxBound :: Int) = ascii 20 (show i)
  | i < 0 = char8 '-' <> digits (show (negate i))
  | otherwise = digits (show i)
  where
    digits s = case (length s - 1) `rem` 18 + 1 of
      n -> ascii 20 (take n s) <> groups (drop n s)
    groups [] = mempty
    groups s = ascii 18 (take 18 s) <> groups (drop 18 s)

floatDec :: Float -> Builder
floatDec = formatFloat generic

doubleDec :: Double -> Builder
doubleDec = formatDouble generic

-- How to write a number, and the digits after the point.
data FloatFormat = MkFloatFormat FormatMode (Maybe Int)

data FormatMode = Scientific | Standard | Generic

standard :: Int -> FloatFormat
standard n = MkFloatFormat Standard (Just n)

standardDefaultPrecision, scientific, generic :: FloatFormat
standardDefaultPrecision = MkFloatFormat Standard Nothing
scientific = MkFloatFormat Scientific Nothing
generic = MkFloatFormat Generic Nothing

formatFloat :: FloatFormat -> Float -> Builder
formatFloat = format

formatDouble :: FloatFormat -> Double -> Builder
formatDouble = format

-- With the shortest digits that read back as the number.
format :: RealFloat a => FloatFormat -> a -> Builder
format (MkFloatFormat mode places) x
  | isNaN x = string7 "NaN"
  | isInfinite x = sign <> string7 "Infinity"
  | x == 0 = string7 ((if isNegativeZero x then "-" else "") ++ (case mode of Scientific -> "0.0e0"; _ -> "0.0"))
  | otherwise = case (mode, floatToDigits 10 (abs x)) of
      (Scientific, (ds, e)) -> exponential ds (e - 1)
      (Generic, (ds, e)) | e < 0 || e > 7 -> exponential ds (e - 1)
      (_, (ds, e)) -> sign <> maybe (shortest ds e) (rounded ds e . max 0) places
  where
    sign = if x < 0 then char7 '-' else mempty
    digits = map (\d -> prim'chr (48 + d))
    -- One part of 32 bytes or fewer.
    exponential ds e = ascii 32 ((if x < 0 then "-" else "") ++ case digits ds of
      [d] -> d : ".0e" ++ show e
      d : more -> d : '.' : more ++ "e" ++ show e
      [] -> "")
    shortest ds e
      | e <= 0 = string7 ("0." ++ replicate (negate e) '0' ++ digits ds)
      | otherwise =
          let whole = take e (digits ds ++ repeat '0')
              part = drop e (digits ds)
          in string7 whole <> char7 '.' <> string7 (if null part then "0" else part)
    rounded ds e p
      | e >= 0 = case roundTo 10 (p + e) ds of (c, is) -> cut (e + c) is
      | otherwise = case roundTo 10 p (replicate (negate e) 0 ++ ds) of
          (c, is) -> cut 1 (if c > 0 then is else 0 : is)
    cut n is = case splitAt n (digits is) of
      (whole, part) ->
        string7 (if null whole then "0" else whole)
          <> (if null part then mempty else char7 '.' <> string7 part)

-- The digits of the low bits of a number, as many as they are asked for or need.
hexOf :: Int -> Int -> String
hexOf n x = go n x ""
  where
    go k y rest = if k <= 0 then rest else go (k - 1) (shiftR y 4) (digit (y .&. 15) : rest)
    digit d = prim'chr (if d < 10 then 48 + d else 87 + d)

hexadecimal :: Int -> Int -> Builder
hexadecimal n x = ascii n (case dropWhile (== '0') (hexOf n x) of
  "" -> "0"
  s -> s)

word8Hex :: Word8 -> Builder
word8Hex x = hexadecimal 2 (prim'word8ToInt x)

word16Hex :: Word16 -> Builder
word16Hex x = hexadecimal 4 (prim'word16ToInt x)

word32Hex :: Word32 -> Builder
word32Hex x = hexadecimal 8 (prim'word32ToInt x)

word64Hex :: Word64 -> Builder
word64Hex x = hexadecimal 16 (prim'word64ToInt x)

wordHex :: Word -> Builder
wordHex x = hexadecimal 16 (fromIntegral x)

int8HexFixed :: Int8 -> Builder
int8HexFixed x = ascii 2 (hexOf 2 (fromIntegral x))

int16HexFixed :: Int16 -> Builder
int16HexFixed x = ascii 4 (hexOf 4 (fromIntegral x))

int32HexFixed :: Int32 -> Builder
int32HexFixed x = ascii 8 (hexOf 8 (fromIntegral x))

int64HexFixed :: Int64 -> Builder
int64HexFixed x = ascii 16 (hexOf 16 (fromIntegral x))

word8HexFixed :: Word8 -> Builder
word8HexFixed x = ascii 2 (hexOf 2 (prim'word8ToInt x))

word16HexFixed :: Word16 -> Builder
word16HexFixed x = ascii 4 (hexOf 4 (prim'word16ToInt x))

word32HexFixed :: Word32 -> Builder
word32HexFixed x = ascii 8 (hexOf 8 (prim'word32ToInt x))

word64HexFixed :: Word64 -> Builder
word64HexFixed x = ascii 16 (hexOf 16 (prim'word64ToInt x))

floatHexFixed :: Float -> Builder
floatHexFixed x = word32HexFixed (castFloatToWord32 x)

doubleHexFixed :: Double -> Builder
doubleHexFixed x = word64HexFixed (castDoubleToWord64 x)

byteStringHex :: B.ByteString -> Builder
byteStringHex = B.foldr (\w rest -> word8HexFixed w <> rest) mempty

lazyByteStringHex :: L.ByteString -> Builder
lazyByteStringHex = foldrChunks (\b rest -> byteStringHex b <> rest) mempty
