-- The standard handles: every environment has them.
module Main where

import Control.Exception (IOException, try)
import qualified Data.ByteString as BS
import qualified Data.Text as T
import qualified Data.Text.IO as TIO
import System.IO
import System.IO.Error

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

main :: IO ()
main = do
  report "empty" (putStr "" >> hPutStr stderr "")
  report "write to stdin" (hPutStr stdin "x")
  report "write nothing to stdin" (hPutStr stdin "")
  report "bytes to stdin" (BS.hPut stdin (BS.pack [65]))
  report "text to stdin" (TIO.hPutStr stdin (T.pack "x"))
  report "flush" (hFlush stdout >> hFlush stderr)
  report "flush stdin" (hFlush stdin)
  report "buffering" (hSetBuffering stdin NoBuffering >> hSetBuffering stdout LineBuffering)
  report "surrogate" (putStr "a\xD800z")
  report "surrogate in a line" (hPutStrLn stdout "b\xDC80z")
  report "outside" (putStr ['c', toEnum 0x10FFFF, 'd'])
  report "text" (TIO.putStr (T.pack "\x3042\x1F600 ") >> TIO.putStrLn (T.pack "\xE9"))
