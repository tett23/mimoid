-- The arguments and the environment. The first argument is the name of a file, which another
-- program can have written.
module Main where

import Control.Exception (IOException, try)
import System.Environment
import System.IO
import System.IO.Error

main :: IO ()
main = do
  args <- getArgs
  print args
  getProgName >>= putStrLn
  lookupEnv "ADR0196_EMPTY" >>= print
  lookupEnv "ADR0196_VALUE" >>= print
  lookupEnv "ADR0196_MISSING" >>= print
  lookupEnv "ADR0196_VALU" >>= print
  getEnv "ADR0196_VALUE" >>= print
  r <- try (getEnv "ADR0196_MISSING") :: IO (Either IOException String)
  print (either isDoesNotExistError (const False) r)
