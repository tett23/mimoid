-- Text IO operations (ADR 0135, ADR 0196).
module Data.Text.IO
  ( putStr
  , putStrLn
  , hPutStr
  , hPutStrLn
  , readFile
  , writeFile
  , appendFile
  , hGetContents
  , getContents
  , interact
  , hGetLine
  , getLine
  ) where

import Prelude (FilePath, IO, fmap, (.), (>>=))
import Data.Text (Text)
import qualified Data.Text as T
import System.IO (Handle, stdin)
import qualified System.IO as IO

putStr :: Text -> IO ()
putStr t = IO.putStr (T.unpack t)

putStrLn :: Text -> IO ()
putStrLn t = IO.putStrLn (T.unpack t)

hPutStr :: Handle -> Text -> IO ()
hPutStr h t = IO.hPutStr h (T.unpack t)

hPutStrLn :: Handle -> Text -> IO ()
hPutStrLn h t = IO.hPutStrLn h (T.unpack t)

readFile :: FilePath -> IO Text
readFile path = fmap T.pack (IO.readFile path)

writeFile :: FilePath -> Text -> IO ()
writeFile path t = IO.writeFile path (T.unpack t)

appendFile :: FilePath -> Text -> IO ()
appendFile path t = IO.appendFile path (T.unpack t)

hGetContents :: Handle -> IO Text
hGetContents h = fmap T.pack (IO.hGetContents' h)

getContents :: IO Text
getContents = hGetContents stdin

interact :: (Text -> Text) -> IO ()
interact f = getContents >>= putStr . f

hGetLine :: Handle -> IO Text
hGetLine h = fmap T.pack (IO.hGetLine h)

getLine :: IO Text
getLine = hGetLine stdin
