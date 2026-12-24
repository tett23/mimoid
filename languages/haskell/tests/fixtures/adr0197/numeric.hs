module Main where
import Control.Exception
import Data.Char (intToDigit, isDigit)
import Numeric

main :: IO ()
main = do
  putStrLn (showIntAtBase 36 (\d -> toEnum (d + if d < 10 then 48 else 87)) (123456789 :: Int) "!")
  putStrLn (showHex (255 :: Int) (' ' : showOct (64 :: Integer) (' ' : showBin (5 :: Int) (' ' : showInt (0 :: Int) ""))))
  putStrLn (showHex (2 ^ 70 :: Integer) "" ++ " " ++ showIntAtBase 2 intToDigit (0 :: Int) "")
  putStrLn (showSigned showInt 7 (-5 :: Int) "" ++ showSigned showInt 6 (-5 :: Int) "" ++ showSigned showInt 7 (5 :: Int) "")
  print (readHex "fFg" :: [(Int, String)], readOct "178" :: [(Int, String)], readBin "1012" :: [(Int, String)])
  print (readDec "12a" :: [(Integer, String)], readDec "" :: [(Int, String)], readDec "-1" :: [(Int, String)])
  print (readInt 3 (`elem` "012") (\c -> fromEnum c - 48) "2103" :: [(Int, String)])
  print (lexDigits "12ab", lexDigits "ab")
  failing (length (showHex (-1 :: Int) ""))
  failing (length (showIntAtBase 1 intToDigit (5 :: Int) ""))
  failing (length (showInt (-1 :: Int) ""))
  failing (errorWithoutStackTrace "plain")
  where
    failing :: Int -> IO ()
    failing x = (evaluate x >>= print) `catch` \(ErrorCall m) -> putStrLn m
