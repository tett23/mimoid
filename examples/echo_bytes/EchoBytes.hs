{-# LANGUAGE BangPatterns #-}
module EchoBytes (echoBytes) where

import qualified Data.ByteString as BS

echoBytes :: BS.ByteString -> (Int, BS.ByteString)
echoBytes b = let !n = BS.length b in (n, b)
