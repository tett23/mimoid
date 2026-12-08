{-# LANGUAGE OverloadedStrings #-}

module Main (main) where

import Data.ByteString qualified as BS
import Data.Text.IO qualified as TIO
import Emet.Parser (parse)
import Peg.Runtime (decodeInput, renderParseError, renderUtf8Error)
import System.Environment (getArgs)
import System.Exit (exitFailure)
import System.IO (stderr)

main :: IO ()
main = do
  args <- getArgs
  bytes <- case args of
    [] -> BS.getContents
    ["-"] -> BS.getContents
    [path] -> BS.readFile path
    _ -> do
      TIO.hPutStrLn stderr "usage: emet-parse [<input.emet|->]"
      exitFailure
  case decodeInput bytes of
    Left err -> do
      TIO.hPutStrLn stderr (renderUtf8Error err)
      exitFailure
    Right src -> case parse src of
      Left err -> do
        TIO.hPutStrLn stderr (renderParseError err)
        exitFailure
      Right jsonOut -> print jsonOut
