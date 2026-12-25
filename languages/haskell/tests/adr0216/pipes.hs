-- I8: which descriptors a child gets, and that no other child keeps a pipe open.
module Main where

import Control.Exception
import System.Exit
import System.IO
import System.Process

main :: IO ()
main = do
  -- Another child starts while `cat` waits for the end of its input.
  (Just i, Just o, _, cat) <- createProcess (proc "cat" []) { std_in = CreatePipe, std_out = CreatePipe }
  sleeper <- spawnProcess "sleep" ["100"]
  hPutStr i "text"
  hClose i
  hGetContents' o >>= putStrLn
  waitForProcess cat >>= print
  terminateProcess sleeper
  _ <- waitForProcess sleeper
  -- The child closes its output long before it ends.
  (_, Just early, _, ph) <- createProcess (proc "sh" ["-c", "exec >&-; exec sleep 100"]) { std_out = CreatePipe }
  hGetContents' early >>= print
  terminateProcess ph
  waitForProcess ph >>= print
  -- One handle serves for both outputs.
  (r, w) <- createPipe
  (_, _, _, both) <- createProcess (proc "sh" ["-c", "echo out; echo err >&2"]) { std_out = UseHandle w, std_err = UseHandle w }
  waitForProcess both >>= print
  hGetContents' r >>= putStr
  try (hPutStr w "closed") >>= putStrLn . either (const "closed" :: IOException -> String) (const "open")
  -- `createProcess_` leaves the handle open.
  (r', w') <- createPipe
  (_, _, _, one) <- createProcess_ "one" (proc "echo" ["one"]) { std_out = UseHandle w' }
  _ <- waitForProcess one
  hPutStrLn w' "two" >> hClose w'
  hGetContents' r' >>= putStr
  -- A stream that is closed.
  readCreateProcessWithExitCode (proc "sh" ["-c", "echo a >&2"]) { std_in = NoStream } "" >>= print
  (_, _, _, none) <- createProcess (proc "sh" ["-c", "(: <&0) 2>/dev/null || exit 1"]) { std_in = NoStream }
  waitForProcess none >>= print
  r2 <- try (withCreateProcess (proc "sleep" ["100"]) { std_in = CreatePipe } (\_ _ _ _ -> throwIO (ExitFailure 1)))
  print (r2 :: Either ExitCode ())
