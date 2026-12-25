{-# LANGUAGE OverloadedStrings #-}
module Main where

import qualified Data.ByteString as B
import qualified Data.ByteString.Lazy as BL
import qualified Data.ByteString.Lazy.Char8 as BC
import qualified Data.Text as T
import qualified Data.Text.Lazy as L
import qualified Data.Text.Lazy.Encoding as LE
import qualified Data.Text.Lazy.Read as LR

-- Every way to cut a list into parts that are not empty.
cuts :: [a] -> [[[a]]]
cuts [] = [[]]
cuts [x] = [[[x]]]
cuts (x : xs) = concat [[[x] : c, (x : head c) : tail c] | c <- cuts xs]

-- The results that are not that of the first cut.
different :: Eq b => ([[a]] -> b) -> [[[a]]] -> Int
different f cs = let r = map f cs in length (filter (/= head r) r)

text :: [String] -> L.Text
text = L.fromChunks . map T.pack

bytes :: [String] -> BL.ByteString
bytes = BL.fromChunks . map (B.pack . map (fromIntegral . fromEnum))

main :: IO ()
main = do
  let a = cuts "ab, a\233\n\12354b,"
      n = cuts "-12.5e3 x"
      u = cuts (map toEnum [97, 195, 169, 227, 129, 130, 240, 159, 152, 128])
  print (length a)
  print
    [ different (L.unpack . L.toUpper . text) a
    , different (L.length . text) a
    , different (L.reverse . text) a
    , different (L.splitOn "b," . text) a
    , different (L.breakOn "a\233" . text) a
    , different (L.breakOnEnd "," . text) a
    , different (L.breakOnAll "," . text) a
    , different (L.replace ", a" "." . text) a
    , different (L.lines . text) a
    , different (L.words . text) a
    , different (L.group . text) a
    , different (L.inits . text) a
    , different (L.tails . text) a
    , different (L.chunksOf 3 . text) a
    , different (\c -> [L.take 4 (text c), L.drop 4 (text c), L.takeEnd 4 (text c), L.dropEnd 4 (text c)]) a
    , different (L.stripPrefix "ab, a" . text) a
    , different (L.stripSuffix "b," . text) a
    , different (L.commonPrefixes "ab, b" . text) a
    , different (\c -> compare (text c) "ab, a\233\n") a
    , different (L.dropWhileEnd (/= 'a') . text) a
    ]
  print
    [ different (\c -> LR.signed LR.decimal (text c) :: Either String (Int, L.Text)) n
    , different (LR.double . text) n
    , different (BC.readInt . bytes) n
    , different (BC.lines . bytes) a
    , different (BL.split 44 . bytes) a
    , different (BL.group . bytes) a
    , different (BL.breakEnd (== 97) . bytes) a
    , different (BL.stripPrefix "ab, " . bytes) a
    , different (BL.stripSuffix "," . bytes) a
    , different (BL.elemIndexEnd 97 . bytes) a
    , different (\c -> [BL.take 4 (bytes c), BL.drop 4 (bytes c), BL.takeEnd 4 (bytes c), BL.dropEnd 4 (bytes c)]) a
    , different (LE.decodeUtf8 . bytes) u
    ]
  print (map (LE.decodeUtf8 . bytes) (take 1 u))
