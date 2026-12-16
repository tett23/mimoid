module EchoBytes (echoBytes) where

import qualified Data.ByteString as BS

echoBytes :: BS.ByteString -> (Int, BS.ByteString)
echoBytes b = (BS.length b, b)
