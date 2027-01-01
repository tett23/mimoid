-- System.Exit (ADR 0190).
module System.Exit
  ( ExitCode (..)
  , exitWith
  , exitFailure
  , exitSuccess
  , die
  ) where

import GHC.Internal.Exception
import GHC.Internal.Handle (stderr)
import GHC.Internal.IO (hPutStrLn)

exitWith :: ExitCode -> IO a
exitWith code = case code of
  ExitFailure 0 -> ioError (IOError Nothing InvalidArgument "exitWith" "ExitFailure 0" Nothing Nothing)
  _ -> throwIO code

exitFailure :: IO a
exitFailure = exitWith (ExitFailure 1)

exitSuccess :: IO a
exitSuccess = exitWith ExitSuccess

die :: String -> IO a
die message = do
  hPutStrLn stderr message
  exitFailure
