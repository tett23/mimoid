{-# LANGUAGE OverloadedStrings #-}
module Main where
import qualified Data.Text as T
-- splits, changes, and joins texts
row :: Int -> T.Text
row i = T.intercalate "," (map (\k -> T.pack (show (i * k))) [1 .. 12])
total :: T.Text -> Int
total t = sum [T.length (T.toUpper (T.strip w)) | w <- T.splitOn "," t, not (T.null w)]
go :: Int -> Int -> Int
go 0 s = s
go i s = let { r = row i; t = s + total r + T.length (T.replace "1" "one" r) } in t `seq` go (i - 1) t
main :: IO ()
main = do
  print (go 1500 0)
  print (length (T.words (T.unwords (map row [1 .. 500]))))
