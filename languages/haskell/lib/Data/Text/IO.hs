-- Text IO operations (ADR 0135).
module Data.Text.IO
  ( putStr
  , putStrLn
  , hPutStr
  , hPutStrLn
  ) where

import Prelude (IO)
import Data.Text (Text)
import qualified Data.Text as T
import System.IO (Handle)
import qualified System.IO as IO

putStr :: Text -> IO ()
putStr t = IO.putStr (T.unpack t)

putStrLn :: Text -> IO ()
putStrLn t = IO.putStrLn (T.unpack t)

hPutStr :: Handle -> Text -> IO ()
hPutStr h t = IO.hPutStr h (T.unpack t)

hPutStrLn :: Handle -> Text -> IO ()
hPutStrLn h t = IO.hPutStrLn h (T.unpack t)
