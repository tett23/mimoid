{-# LANGUAGE BangPatterns #-}
-- System.Process (ADR 0216). The names and their meaning are those of process 1.6.26.1. A child
-- is started by `posix_spawnp`, and is not a job of its own: the fields for that are exceptions.
module System.Process
  ( createProcess
  , createProcess_
  , shell
  , proc
  , CreateProcess (..)
  , CmdSpec (..)
  , StdStream (..)
  , ProcessHandle
  , callProcess
  , callCommand
  , spawnProcess
  , spawnCommand
  , readCreateProcess
  , readProcess
  , readCreateProcessWithExitCode
  , readProcessWithExitCode
  , withCreateProcess
  , cleanupProcess
  , showCommandForUser
  , Pid
  , getPid
  , getCurrentPid
  , waitForProcess
  , getProcessExitCode
  , terminateProcess
  , createPipe
  , system
  , rawSystem
  ) where

import Control.Exception
import Control.Monad (unless, when)
import Data.Char (isAlphaNum)
import Data.IORef
import Data.Maybe (isJust)
import Data.String (IsString (..))
import GHC.Internal.Conc
import GHC.Internal.Exception (IOErrorType (..), IOException (..))
import GHC.Internal.Handle (Handle (..), handleNumber)
import GHC.Internal.IO (Prim'Bytes, encodePath, hClose, hGetContents', hPutStr)
import GHC.Internal.IOError (ioErrFromCode)
import GHC.Internal.Posix (CGid, CPid, CUid)
import System.Exit (ExitCode (..))

prim'bytesNew :: Int -> IO Prim'Bytes
prim'bytesGet :: Prim'Bytes -> Int -> Int
-- Starts a process, writes the ends of its pipes, and returns its number.
prim'procSpawn :: Prim'Bytes -> Prim'Bytes -> IO Int
-- With 1, waits until the process has ended. With 0, takes its status, or returns -15.
prim'procWait :: Int -> Int -> IO Int
prim'procSignal :: Int -> Int -> IO Int
prim'pipe :: Prim'Bytes -> IO Int
prim'getPid :: IO Int

type Pid = CPid

data CreateProcess = CreateProcess
  { cmdspec :: CmdSpec
  , cwd :: Maybe FilePath
  , env :: Maybe [(String, String)]
  , std_in :: StdStream
  , std_out :: StdStream
  , std_err :: StdStream
  , close_fds :: Bool
  , create_group :: Bool
  , delegate_ctlc :: Bool
  , detach_console :: Bool
  , create_new_console :: Bool
  , new_session :: Bool
  , child_group :: Maybe CGid
  , child_user :: Maybe CUid
  , use_process_jobs :: Bool
  }
  deriving (Show, Eq)

data CmdSpec
  = ShellCommand String
  | RawCommand FilePath [String]
  deriving (Show, Eq)

instance IsString CmdSpec where
  fromString = ShellCommand

data StdStream
  = Inherit
  | UseHandle Handle
  | CreatePipe
  | NoStream
  deriving (Eq, Show)

-- The number of the process, and its exit code once a thread has taken it. The number belongs to
-- this process until then.
data ProcessHandle = Prim'ProcessHandle Int (IORef (Maybe ExitCode))

-- Making processes -----------------------------------------------------------------------

proc :: FilePath -> [String] -> CreateProcess
proc cmd args = command (RawCommand cmd args)

shell :: String -> CreateProcess
shell cmd = command (ShellCommand cmd)

command :: CmdSpec -> CreateProcess
command spec = CreateProcess
  { cmdspec = spec
  , cwd = Nothing
  , env = Nothing
  , std_in = Inherit
  , std_out = Inherit
  , std_err = Inherit
  , close_fds = False
  , create_group = False
  , delegate_ctlc = False
  , detach_console = False
  , create_new_console = False
  , new_session = False
  , child_group = Nothing
  , child_user = Nothing
  , use_process_jobs = False
  }

createProcess :: CreateProcess -> IO (Maybe Handle, Maybe Handle, Maybe Handle, ProcessHandle)
createProcess cp = do
  r <- createProcess_ "createProcess" cp
  mapM_ close [std_in cp, std_out cp, std_err cp]
  return r
  where
    close s = case s of
      UseHandle h -> when (handleNumber h > 2) (hClose h)
      _ -> return ()

createProcess_ :: String -> CreateProcess -> IO (Maybe Handle, Maybe Handle, Maybe Handle, ProcessHandle)
createProcess_ fun cp = do
  mapM_ (\(name, used) -> when used (failure UnsupportedOperation (name ++ " is not supported")))
    [ ("close_fds", close_fds cp)
    , ("create_group", create_group cp)
    , ("delegate_ctlc", delegate_ctlc cp)
    , ("new_session", new_session cp)
    , ("child_group", isJust (child_group cp))
    , ("child_user", isJust (child_user cp))
    ]
  when (any (elem '\0') fields) (failure InvalidArgument "a string has the character U+0000")
  request <- encodePath (concatMap (++ "\0") fields)
  ends <- prim'bytesNew 24
  n <- prim'procSpawn request ends
  when (n < 0) (throwIO (ioErrFromCode (fun ++ ": posix_spawnp") (Just path) n))
  status <- newIORef Nothing
  return (pipe ends 0, pipe ends 1, pipe ends 2, Prim'ProcessHandle n status)
  where
    failure :: IOErrorType -> String -> IO ()
    failure kind what = throwIO (IOError Nothing kind fun what Nothing (Just path))
    (path, args) = case cmdspec cp of
      ShellCommand s -> ("/bin/sh", ["-c", s])
      RawCommand file rest -> (file, rest)
    fields =
      map stream [std_in cp, std_out cp, std_err cp]
        ++ [maybe "-" ('+' :) (cwd cp), show (length args + 1), path]
        ++ args
        ++ (case env cp of
          Nothing -> ["-"]
          Just vars -> ('+' : show (length vars)) : map (\(name, value) -> name ++ "=" ++ value) vars)
    stream s = case s of
      Inherit -> "-1"
      NoStream -> "-2"
      CreatePipe -> "-3"
      UseHandle h -> show (handleNumber h)
    pipe ends i = case word ends (2 * i) of
      0 -> Nothing
      h -> Just (Prim'Handle h ("fd:" ++ show (word ends (2 * i + 1))))

-- The number `i` of the ones that the host wrote with 4 bytes each.
word :: Prim'Bytes -> Int -> Int
word b i = at 0 + 256 * (at 1 + 256 * (at 2 + 256 * at 3))
  where
    at k = prim'bytesGet b (4 * i + k)

withCreateProcess
  :: CreateProcess
  -> (Maybe Handle -> Maybe Handle -> Maybe Handle -> ProcessHandle -> IO a)
  -> IO a
withCreateProcess cp action =
  bracket (createProcess cp) cleanupProcess (\(i, o, e, ph) -> action i o e ph)

-- Cleans up only after an exception.
withProcess
  :: String
  -> CreateProcess
  -> (Maybe Handle -> Maybe Handle -> Maybe Handle -> ProcessHandle -> IO a)
  -> IO a
withProcess fun cp action =
  bracketOnError (createProcess_ fun cp) cleanupProcess (\(i, o, e, ph) -> action i o e ph)

cleanupProcess :: (Maybe Handle, Maybe Handle, Maybe Handle, ProcessHandle) -> IO ()
cleanupProcess (i, o, e, ph) = do
  terminateProcess ph
  mapM_ (ignoreVanished . hClose) i
  mapM_ hClose o
  mapM_ hClose e
  _ <- forkIO (waitForProcess ph >> return ())
  return ()

spawnProcess :: FilePath -> [String] -> IO ProcessHandle
spawnProcess cmd args = fmap processOf (createProcess_ "spawnProcess" (proc cmd args))

spawnCommand :: String -> IO ProcessHandle
spawnCommand cmd = fmap processOf (createProcess_ "spawnCommand" (shell cmd))

processOf :: (a, b, c, ProcessHandle) -> ProcessHandle
processOf (_, _, _, ph) = ph

createPipe :: IO (Handle, Handle)
createPipe = do
  ends <- prim'bytesNew 16
  rc <- prim'pipe ends
  when (rc < 0) (throwIO (ioErrFromCode "createPipe" Nothing rc))
  let end i = Prim'Handle (word ends i) ("<file descriptor: " ++ show (word ends (i + 1)) ++ ">")
  return (end 0, end 2)

-- Running a process to its end -----------------------------------------------------------

callProcess :: FilePath -> [String] -> IO ()
callProcess cmd args = call "callProcess" (proc cmd args)

callCommand :: String -> IO ()
callCommand cmd = call "callCommand" (shell cmd)

call :: String -> CreateProcess -> IO ()
call fun cp = withProcess fun cp (\_ _ _ ph -> waitForProcess ph) >>= succeed fun cp

-- Throws an exception for an exit code that tells a failure.
succeed :: String -> CreateProcess -> ExitCode -> IO ()
succeed fun cp code = case code of
  ExitSuccess -> return ()
  ExitFailure n -> throwIO (IOError Nothing OtherError (text n) "" Nothing Nothing)
  where
    text n = fun ++ ": " ++ unwords (words' ++ ["(exit " ++ show n ++ ")"])
    words' = case cmdspec cp of
      ShellCommand s -> [s]
      RawCommand cmd args -> cmd : map show args

system :: String -> IO ExitCode
system "" = throwIO (IOError Nothing InvalidArgument "system" "null command" Nothing Nothing)
system cmd = createProcess_ "system" (shell cmd) >>= waitForProcess . processOf

rawSystem :: String -> [String] -> IO ExitCode
rawSystem cmd args = createProcess_ "rawSystem" (proc cmd args) >>= waitForProcess . processOf

readProcess :: FilePath -> [String] -> String -> IO String
readProcess cmd args = readCreateProcess (proc cmd args)

readCreateProcess :: CreateProcess -> String -> IO String
readCreateProcess cp input = do
  (code, out) <- withProcess "readCreateProcess" cp { std_in = CreatePipe, std_out = CreatePipe } $
    \i o _ ph -> do
      waitOut <- reading o
      feed i input
      out <- waitOut
      code <- waitForProcess ph
      return (code, out)
  succeed "readCreateProcess" cp code
  return out

readProcessWithExitCode :: FilePath -> [String] -> String -> IO (ExitCode, String, String)
readProcessWithExitCode cmd args = readCreateProcessWithExitCode (proc cmd args)

readCreateProcessWithExitCode :: CreateProcess -> String -> IO (ExitCode, String, String)
readCreateProcessWithExitCode cp input =
  withProcess "readCreateProcessWithExitCode" piped $ \i o e ph -> do
    waitOut <- reading o
    waitErr <- reading e
    feed i input
    out <- waitOut
    err <- waitErr
    code <- waitForProcess ph
    return (code, out, err)
  where
    piped = cp { std_in = CreatePipe, std_out = CreatePipe, std_err = CreatePipe }

-- Reads to the end in another thread. The result waits for it.
reading :: Maybe Handle -> IO (IO String)
reading Nothing = return (return "")
reading (Just h) = do
  done <- newEmptyMVar
  _ <- forkIO (try (hGetContents' h) >>= putMVar done)
  return (takeMVar done >>= either (\e -> throwIO (e :: SomeException)) return)

-- Writes the whole input. The process can end before it has read it.
feed :: Maybe Handle -> String -> IO ()
feed Nothing _ = return ()
feed (Just h) input = do
  unless (null input) (ignoreVanished (hPutStr h input))
  ignoreVanished (hClose h)

ignoreVanished :: IO () -> IO ()
ignoreVanished action = action `catch` \e -> case e of
  IOError _ ResourceVanished _ _ _ _ -> return ()
  _ -> throwIO e

-- The end of a process -------------------------------------------------------------------

waitForProcess :: ProcessHandle -> IO ExitCode
waitForProcess ph@(Prim'ProcessHandle n status) = readIORef status >>= \known -> case known of
  Just code -> return code
  Nothing -> do
    -- Another thread can take the exit code while this one waits, so it is looked up again.
    rc <- prim'procWait n 1
    ended <- getProcessExitCode ph
    case ended of
      Just code -> return code
      Nothing -> throwIO (ioErrFromCode "waitForProcess" Nothing rc)

getProcessExitCode :: ProcessHandle -> IO (Maybe ExitCode)
getProcessExitCode (Prim'ProcessHandle !n !status) = prim'holdTurn (readIORef status >>= \known -> case known of
  Just _ -> return known
  Nothing -> do
    -- The system gives the exit code once, so no other thread may ask before it is written.
    rc <- prim'procWait n 0
    if rc < 0 then return Nothing else do
      let code = if rc == 0 then ExitSuccess else ExitFailure (if rc < 256 then rc else 256 - rc)
      writeIORef status $! Just $! code
      return (Just code))

-- A process that has ended is no failure.
terminateProcess :: ProcessHandle -> IO ()
terminateProcess (Prim'ProcessHandle n status) = readIORef status >>= \known -> case known of
  Just _ -> return ()
  Nothing -> prim'procSignal n 15 >> return ()

getPid :: ProcessHandle -> IO (Maybe Pid)
getPid (Prim'ProcessHandle n status) = fmap (maybe (Just (fromIntegral n)) (const Nothing)) (readIORef status)

getCurrentPid :: IO Pid
getCurrentPid = do
  n <- prim'getPid
  when (n < 0) (throwIO (ioErrFromCode "getCurrentPid" Nothing n))
  return (fromIntegral n)

-- Text -----------------------------------------------------------------------------------

showCommandForUser :: FilePath -> [String] -> String
showCommandForUser cmd args = unwords (map quoted (cmd : args))
  where
    quoted "" = "''"
    quoted s
      | all plain s = s
      | otherwise = '\'' : foldr escape "'" s
    escape c rest = if c == '\'' then "'\\''" ++ rest else c : rest
    plain c = isAlphaNum c || c `elem` "-_.,/"
