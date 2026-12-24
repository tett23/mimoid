-- System.Exit (ADR 0190).
module System.Exit
  ( ExitCode (..)
  , exitWith
  , exitFailure
  , exitSuccess
  , die
  ) where

import GHC.Internal.Exception

prim'hPutStr :: Int -> String -> IO Int

exitWith :: ExitCode -> IO a
exitWith code = case code of
  ExitFailure 0 -> ioError (IOException InvalidArgument "exitWith" "ExitFailure 0" Nothing Nothing)
  _ -> throwIO code

exitFailure :: IO a
exitFailure = exitWith (ExitFailure 1)

exitSuccess :: IO a
exitSuccess = exitWith ExitSuccess

die :: String -> IO a
die message = do
  _ <- prim'hPutStr 2 (message ++ "\n")
  exitFailure
