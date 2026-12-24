module Main where

import Data.Ratio
import Numeric

main :: IO ()
main = do
  print (Just (-1 % 2 :: Rational))
  putStrLn (showsPrec 7 (1 % 2 :: Rational) "" ++ " " ++ showsPrec 8 (1 % 2 :: Rational) "")
  print (map reads ["3 % 6", "(-3) % 6 x", "0.5", "3", "-3 % 6", "((3) % (6))", "(3%6)", "3 %% 6", "3 % -6"] :: [[(Rational, String)]])
  print (reads "[1 % 2,3 % 9]" :: [([Ratio Int], String)])
  print ([1/2 .. 3] :: [Rational], [0, 1/3 .. 1] :: [Rational], fromEnum (-7/2 :: Rational))
  print ([3, 5/2 .. 1] :: [Rational], take 3 [1/3 ..] :: [Rational], [succ (1/3), toEnum 4 :: Rational])
  print (map readFloat ["1.25e-1xyz", " 12", "-1", ".5", "1.", "0x1F", "", "12e", "1e+2", "0e10"] :: [[(Rational, String)]])
  print (map readFloat ["NaN", "1e400", "0.1", "Infinity"] :: [[(Double, String)]])
  print (map readFloat ["1.00000005960464477539062500000001", "0.1", "1e39"] :: [[(Float, String)]])
  print (map (readSigned readFloat) ["-1.5e2 z", "(-1.5)", "-(1.5)", "+1", " - 2", "((3))", "--5", "2.5)"] :: [[(Rational, String)]])
  print (map (readSigned readHex) ["-ff z", "(-a)", "1f"] :: [[(Int, String)]])
