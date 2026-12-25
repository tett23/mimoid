{-# LANGUAGE MagicHash #-}
{-# LANGUAGE OverloadedStrings #-}
module Main (main) where

import Data.String (IsString (..))
import qualified Data.Text as T
import GHC.Exts (Char (..), indexCharOffAddr#)
import Golem.Syntax.Chars (codePointText, firstUnwritable)

-- A type that keeps the numbers of the characters.
newtype Codes = Codes [Int] deriving (Eq, Show)

instance IsString Codes where
  fromString = Codes . map fromEnum

isCodes :: Codes -> Bool
isCodes "a\xD800" = True
isCodes _ = False

main :: IO ()
main = do
  print (map firstUnwritable ["", "abc", "a\tb\n\r", "a\0b", "\x1F", "\x7F\x85", "a\xFFFE", "\xFFFF", "\xFFFD", "\x10FFFF", "あ\x1"])
  print (firstUnwritable (T.pack "a\xD800"))
  print (map codePointText ['\1', 'a', '\xD800', '\xFFFF', '\x10FFFF'])
  print ("a\xD800" :: Codes, "\xD83D\xDE00" :: Codes)
  print (map isCodes ["a\xD800", "a\xFFFD", "a"])
  let bytes = "\xFF\x80z"#
  print (map fromEnum [C# (indexCharOffAddr# bytes 0#), C# (indexCharOffAddr# bytes 1#), C# (indexCharOffAddr# bytes 2#)])
