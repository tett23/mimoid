-- I7: the ends of processes, and the functions of System.Process.
module Main where

import Control.Concurrent
import Control.Exception
import Control.Monad
import System.Exit
import System.IO
import System.IO.Error
import System.Process

sh :: String -> CreateProcess
sh script = proc "sh" ["-c", script]

main :: IO ()
main = do
  forM_ ["exit 0", "exit 2", "exit 300", "kill -9 $$"] $ \script -> do
    (_, _, _, ph) <- createProcess (sh script)
    first <- waitForProcess ph
    again <- waitForProcess ph
    print (first, first == again)
    getProcessExitCode ph >>= print
    getPid ph >>= print
  -- Two threads wait for the same process.
  (_, _, _, ph) <- createProcess (sh "sleep 0.1; exit 7")
  codes <- newEmptyMVar
  replicateM_ 2 (forkIO (waitForProcess ph >>= putMVar codes))
  getProcessExitCode ph >>= print
  fmap (maybe False (> 0)) (getPid ph) >>= print
  replicateM 2 (takeMVar codes) >>= print
  sleeper <- spawnProcess "sleep" ["100"]
  terminateProcess sleeper
  waitForProcess sleeper >>= print
  terminateProcess sleeper
  -- Failures.
  forM_ [proc "nope-xyz" ["a"], (proc "true" []) { cwd = Just "/nope-xyz" }] $ \cp -> do
    r <- try (createProcess cp)
    putStrLn (either (\e -> show (isDoesNotExistError e, ioeGetFileName' e)) (const "made") r)
  shown (callProcess "sh" ["-c", "exit 2"])
  shown (callCommand "exit 3")
  shown (readProcess "sh" ["-c", "exit 4"] "" >>= putStrLn)
  shown (void (system ""))
  callProcess "true" []
  callCommand "true"
  system "exit 5" >>= print
  rawSystem "sh" ["-c", "exit 6"] >>= print
  spawnCommand "exit 8" >>= waitForProcess >>= print
  -- Text.
  readProcess "cat" [] "\955x\n" >>= putStr
  let long = concatMap show [1 .. 180000 :: Int]
  copy <- readProcess "cat" [] long
  print (length copy, copy == long)
  readProcess "true" [] long >>= print
  readProcessWithExitCode "sh" ["-c", "cat; echo err >&2; exit 9"] "in" >>= print
  readCreateProcess ((shell "pwd; echo $A$B") { cwd = Just "/", env = Just [("A", "1"), ("B", "x y")] }) "" >>= putStr
  -- A child does not ignore the signal of a closed pipe.
  readProcess "sh" ["-c", "sh -c 'yes; echo $? >&2' 2>/dev/null | head -1; exit 0"] "" >>= putStr
  (_, Just out, _, yes) <- createProcess (proc "yes" []) { std_out = CreatePipe }
  hClose out
  waitForProcess yes >>= print
  -- Values.
  print (proc "a" ["b c"])
  print ((shell "x") { std_in = NoStream, std_err = CreatePipe } == shell "x")
  putStrLn (showCommandForUser "a.sh" ["", "b c", "it's", "d-e_f,g/h"])
  me <- getCurrentPid
  parent <- readProcess "sh" ["-c", "echo $PPID"] ""
  print (show me ++ "\n" == parent)
  where
    shown action = try action >>= putStrLn . either (\e -> show (e :: IOException)) (const "ok")
    ioeGetFileName' e = takeWhile (/= ':') (show (e :: IOException))
