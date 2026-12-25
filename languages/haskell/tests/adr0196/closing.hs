-- The state of the standard handles.
module Main where

import Control.Exception (IOException, try)
import qualified Data.ByteString as BS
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
  report "read stdout" (BS.hGetSome stdout 1 >>= print)
  roundtrip <- mkTextEncoding "UTF-8//ROUNDTRIP"
  hSetEncoding stderr roundtrip
  hPutStr stderr "\xDCFF"
  report "not a byte" (hPutStr stderr "x\xDC7F")
  hSetBinaryMode stderr True
  hPutStr stderr "\xFF\x141"
  hSetBinaryMode stderr False
  hPutStr stderr "\xFF"
  report "unknown encoding" (mkTextEncoding "no such encoding" >>= hSetEncoding stderr)
  ready <- hWaitForInput stdin 10000
  first <- BS.hGetSome stdin 2
  print (ready, first)
  hSetEncoding stdin roundtrip
  rest <- hGetContents' stdin
  print rest
  report "wait after the end" (hWaitForInput stdin 0 >>= print)
  report "read a closed handle" (BS.hGetSome stdin 1 >>= print)
  hClose stderr
  hClose stderr
  report "write to a closed handle" (hPutStr stderr "")
  report "flush a closed handle" (hFlush stderr)
