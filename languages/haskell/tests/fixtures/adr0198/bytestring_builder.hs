{-# LANGUAGE OverloadedStrings #-}
module Main where
import qualified Data.ByteString as B
import qualified Data.ByteString.Lazy as L
import qualified Data.ByteString.Short as Sh
import Data.ByteString.Builder
import Data.ByteString.Builder.Internal (byteStringCopy, byteStringInsert, byteStringThreshold)
import Data.Word
import Data.Int

ch :: Builder -> [Int]
ch = map B.length . L.toChunks . toLazyByteString

r :: Builder -> IO ()
r = print . L.unpack . toLazyByteString

main :: IO ()
main = do
  r (word8 1 <> int8 (-1) <> word16BE 258 <> word16LE 258 <> word32BE 16909060 <> word32LE 16909060)
  r (word64BE 72623859790382856 <> word64LE 72623859790382856 <> int16BE (-2) <> int32LE (-2) <> int64BE (-2))
  r (floatBE 1.5 <> floatLE 1.5 <> doubleBE 1.5 <> doubleLE (-0.1))
  r (char7 '\955' <> string7 "a\955" <> char8 '\955' <> string8 "a\1023" <> charUtf8 '\955' <> stringUtf8 "a\955\1234\128512\0")
  r (intDec (-12) <> integerDec 123456789012345678901234567890 <> wordDec 7 <> word8Dec 255 <> int64Dec minBound <> word64Dec maxBound)
  r (floatDec 1.5 <> char7 ' ' <> doubleDec 1.0e-2 <> char7 ' ' <> doubleDec 1e22 <> char7 ' ' <> doubleDec (0/0) <> doubleDec (-1/0) <> floatDec 3.4028235e38 <> char7 ' ' <> doubleDec 123456.789)
  r (wordHex 255 <> word8Hex 10 <> word16Hex 4096 <> word32Hex 0 <> word64Hex maxBound)
  r (word8HexFixed 10 <> word16HexFixed 10 <> word32HexFixed 10 <> word64HexFixed 10 <> int8HexFixed (-1) <> int64HexFixed 5)
  r (floatHexFixed 1.5 <> doubleHexFixed 1.5 <> byteStringHex "abc\255" <> lazyByteStringHex "xyz")
  r (byteString "abc" <> lazyByteString "def" <> shortByteString (Sh.toShort "ghi") <> mempty <> "lit")
  print (ch (mconcat (replicate 100000 (word8 1))), ch (mconcat (replicate 20000 (intDec 1234567))), ch (stringUtf8 (replicate 40000 'a')))
  print (ch (byteString (B.replicate 8160 1)), ch (byteString (B.replicate 8161 1)), ch (byteString (B.replicate 100000 1)))
  print (ch (word8 1 <> byteString (B.replicate 5000 1)), ch (word8 1 <> byteString (B.replicate 9000 1) <> word8 2), ch (word8 1 <> lazyByteString (L.replicate 9000 1)))
  print (ch (mconcat (replicate 9000 (word64BE 1))), ch (mconcat (replicate 9000 (doubleDec 0.1))), ch (mconcat (replicate 9000 (floatDec 0.1))))
  print (ch (mconcat (replicate 9000 (integerDec 1))), ch (mconcat (replicate 9000 (charUtf8 'a'))), ch (mconcat (replicate 9000 (wordHex 1))))
  print (ch (byteStringHex (B.replicate 9000 1)), ch (integerDec (10 ^ (9000 :: Int))), ch (byteStringCopy (B.replicate 9000 1)))
  print (ch (byteStringInsert "a" <> byteStringInsert "b"), ch (byteStringThreshold 2 "abc" <> word8 1), ch mempty)
  let xs = [0, -0.0, 1, -1.5, 0.1, 1.0e-2, 123456.789, 1.0e7, 12345678.9, 1.0e22, 5.0e-324, 0/0, -1/0, 999.995, 0.05, 2.5] :: [Double]
  print [toLazyByteString (formatDouble f x) | f <- [generic, scientific, standardDefaultPrecision, standard 0, standard 1, standard 3, standard (-1)], x <- xs]
  print (map (toLazyByteString . formatFloat scientific) [0.1, 1.0e-5], ch (mconcat (replicate 9000 (floatDec 1.0e-5))), ch (mconcat (replicate 9000 (doubleDec 1.0e-5))))
