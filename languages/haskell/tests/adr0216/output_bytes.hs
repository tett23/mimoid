-- I2: `ProcessBytes` of peg-hs reads two outputs that fill their pipes.
module Main where

import qualified Data.ByteString as BS
import ProcessBytes
import System.Exit
import System.IO

main :: IO ()
main = do
  hSetBuffering stdout NoBuffering
  -- 3,000,000 bytes to the standard error, and then 2,000,000 to the standard output.
  sizes "head -c 3000000 /dev/zero >&2; head -c 2000000 /dev/zero"
  sizes "true"
  mapM_ (\n -> sizes ("head -c " ++ show n ++ " /dev/zero; head -c " ++ show n ++ " /dev/zero >&2"))
    [1, 65536, 65537 :: Int]
  (code, out, err) <- readProcessBytes "sh" ["-c", "printf '\\377a'; printf '\\0' >&2; cat; exit 3"]
  print (code, BS.unpack out, BS.unpack err)
  streamProcessBytes "sh" ["-c", "cat; echo streamed; exit 4"] >>= print
  where
    sizes :: String -> IO ()
    sizes script = do
      (code, out, err) <- readProcessBytes "sh" ["-c", script]
      print (code == ExitSuccess, BS.length out, BS.length err)
