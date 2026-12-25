{-# LANGUAGE OverloadedStrings #-}
module Main where

import Data.ByteString.Internal

main :: IO ()
main = do
  let b = "ab\200" :: ByteString
  print b
  print (b == mempty, compare b "ac")
  print (b <> "c", mconcat [b, mempty, b])
