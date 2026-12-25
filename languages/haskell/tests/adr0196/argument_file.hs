module Main where

import System.Environment
import System.IO

main :: IO ()
main = do
  [path] <- getArgs
  writeFile path "written"
  withFile path ReadMode hGetContents' >>= putStr
