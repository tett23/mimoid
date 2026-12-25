-- The start of the programs `files_*.hs`. They run in an empty directory, with a file `locked`
-- without permissions.
module Main where

import Control.Exception (Exception, IOException, throwIO, try)
import qualified Data.ByteString as BS
import qualified Data.Text as T
import qualified Data.Text.IO as TIO
import System.IO
import System.IO.Error

data Stop = Stop deriving Show

instance Exception Stop

report :: String -> IO () -> IO ()
report name action = do
  r <- try action
  putStrLn (name ++ ": " ++ either describe (const "ok") r)

describe :: IOException -> String
describe e = unwords (filter (within (show e)) kinds ++ [takeWhile (/= ':') (show e)])
  where
    within s kind = take (length kind) s == kind || (not (null s) && within (drop 1 s) kind)
    kinds =
      [ "does not exist", "permission denied", "unsupported operation", "resource busy"
      , "inappropriate type", "illegal operation", "invalid argument"
      ]

openAndClose :: IOMode -> FilePath -> IO ()
openAndClose mode path = openFile path mode >>= hClose

main :: IO ()
main = do
