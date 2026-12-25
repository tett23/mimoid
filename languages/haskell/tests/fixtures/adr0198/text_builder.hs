{-# LANGUAGE OverloadedStrings #-}
module Main where
import qualified Data.Text as T
import qualified Data.Text.Lazy as L
import Data.Text.Lazy.Builder
import Data.Text.Lazy.Builder.Int
import Data.Text.Lazy.Builder.RealFloat
import qualified Data.Text.Read as R
import qualified Data.Text.Lazy.Read as LR
import qualified Data.Text.Lazy.IO as LIO
import Data.Int

ch :: Builder -> [Int]
ch = map T.length . L.toChunks . toLazyText

r :: Builder -> IO ()
r b = print (toLazyText b, ch b)

main :: IO ()
main = do
  r (singleton 'a' <> fromText "b\233" <> fromString "c\12354" <> fromLazyText (L.fromChunks ["x", "y"]) <> "lit")
  r (singleton 'a' <> flush <> singleton 'b' <> flush <> flush <> mempty)
  r (singleton '\xD800' <> fromString "\xDFFF")
  print [ch (fromString (replicate n 'a')) | n <- [0, 1, 108, 109, 110, 112, 113, 300]]
  print [ch (mconcat (replicate n (singleton 'a'))) | n <- [0, 1, 108, 109, 110, 112, 113, 300]]
  print [ch (fromText (T.replicate n "a") <> singleton 'b' <> fromText (T.replicate n "a")) | n <- [0, 1, 56, 57, 108, 112, 113, 128, 129]]
  print [ch (mconcat (replicate 40 (fromText (T.replicate n "ab")))) | n <- [5, 40, 64, 65]]
  print (map T.length (L.toChunks (toLazyTextWith 10 (mconcat (replicate 30 (singleton 'a'))))), map T.length (L.toChunks (toLazyTextWith 3 "abcdef")))
  print (ch (mconcat (replicate 50 (decimal (1234567 :: Int)))), ch (mconcat (replicate 50 (hexadecimal (0x1234567 :: Int)))))
  print (singleton 'a' == "a", compare (singleton 'a') "b", "a\"" :: Builder)
  print (map (toLazyText . decimal) [0, 9, 10, 99, 100, -1, -128, -129, maxBound, minBound :: Int], toLazyText (decimal (minBound :: Int8)))
  print (toLazyText (decimal (12345678901234567890123 :: Integer)), toLazyText (hexadecimal (255 :: Integer)), toLazyText (hexadecimal (0 :: Int)))
  let xs = [0, 1, -1.5, 0.1, 1.0e-2, 123456.789, 1.0e7, 12345678.9, 1.0e22, 5.0e-324, 0/0, 1/0, -1/0, 999.995, 0.05] :: [Double]
  print (map (toLazyText . realFloat) xs)
  print [map (toLazyText . formatRealFloat f d) xs | f <- [Exponent, Fixed, Generic], d <- [Nothing, Just 0, Just 1, Just 3]]
  print (toLazyText (realFloat (0.1 :: Float)), [minBound .. maxBound :: FPFormat])
  let inputs = ["", "a", "12", "12ab", "-12", "+12", "0x1F", "1F", "1.5", "-1.5e3x", "1.", "1.e5", "1e", "1e+2", ".5", "0.1e-2", "1.25e400", "123456789012345678901", "\233", "+", "0x", "FFg"] :: [T.Text]
  mapM_ (\t -> do
    print (R.decimal t :: Either String (Int, T.Text), R.hexadecimal t :: Either String (Int, T.Text), R.signed R.decimal t :: Either String (Integer, T.Text))
    print (R.double t, R.rational t :: Either String (Double, T.Text))
    let l = L.fromChunks (map T.singleton (T.unpack t))
    print (LR.decimal l :: Either String (Int, L.Text), LR.hexadecimal l :: Either String (Int, L.Text), LR.signed LR.decimal l :: Either String (Integer, L.Text))
    print (LR.double l)) inputs
  print (R.decimal "300" :: Either String (Int8, T.Text))
  LIO.putStr (L.fromChunks ["a", "b"]) >> LIO.putStrLn (L.fromChunks ["c", "d"])
