-- The operations of the system on paths (ADR 0212). Each gives a result or a negative number,
-- and those with a name of a function as the first argument throw the failure.
module GHC.Internal.Path
  ( Permissions (..)
  , XdgDirectory (..)
  , XdgDirectoryList (..)
  , Kind (..)
  , kindOf
  , kind
  , size
  , modeOf
  , access
  , createDirectoryWithMode
  , unlink
  , rmdir
  , rename
  , chmod
  , symlink
  , copy
  , entries
  , readlink
  , realpath
  , workingDirectory
  , changeDirectory
  , homeOfUser
  , checked
  , encoded
  ) where

import Control.Exception (throwIO)
import GHC.Internal.IO (Prim'Bytes, decodePath, encodePath)
import GHC.Internal.IOError (ioErrFromCode)

prim'bytesNew :: Int -> IO Prim'Bytes
prim'pathStat :: Prim'Bytes -> Int -> Int -> IO Int
prim'pathAccess :: Prim'Bytes -> Int -> IO Int
prim'pathMkdir :: Prim'Bytes -> Int -> IO Int
prim'pathUnlink :: Prim'Bytes -> IO Int
prim'pathRmdir :: Prim'Bytes -> IO Int
prim'pathRename :: Prim'Bytes -> Prim'Bytes -> IO Int
prim'pathChmod :: Prim'Bytes -> Int -> IO Int
prim'pathSymlink :: Prim'Bytes -> Prim'Bytes -> IO Int
prim'pathCopy :: Prim'Bytes -> Prim'Bytes -> IO Int
prim'dirInto :: Prim'Bytes -> Prim'Bytes -> Int -> IO Int
prim'readlinkInto :: Prim'Bytes -> Prim'Bytes -> Int -> IO Int
prim'realpathInto :: Prim'Bytes -> Prim'Bytes -> Int -> IO Int
prim'cwdInto :: Prim'Bytes -> Int -> IO Int
prim'chdir :: Prim'Bytes -> IO Int
prim'homeInto :: Prim'Bytes -> Int -> IO Int

-- The types of `System.Directory`, which hides the constructor of the first.
data Permissions = Permissions
  { readable :: Bool
  , writable :: Bool
  , executable :: Bool
  , searchable :: Bool
  }
  deriving (Eq, Ord, Show)

data XdgDirectory = XdgData | XdgConfig | XdgCache | XdgState
  deriving (Bounded, Enum, Eq, Ord, Show)

data XdgDirectoryList = XdgDataDirs | XdgConfigDirs
  deriving (Bounded, Enum, Eq, Ord, Show)

data Kind = File | Directory | Link
  deriving Eq

-- An invalid argument.
invalid :: Int
invalid = -13

-- Gives the bytes of a path to `act`. The system does not see a path with a NUL.
encoded :: FilePath -> (Prim'Bytes -> IO Int) -> IO Int
encoded path act = do
  bytes <- encodePath path
  if elem '\NUL' path then return invalid else act bytes

checked :: String -> FilePath -> Int -> IO Int
checked loc path rc
  | rc < 0 = throwIO (ioErrFromCode loc (Just path) rc)
  | otherwise = return rc

-- `follow` tells if a link stands for its target.
stat :: Bool -> Int -> FilePath -> IO Int
stat follow field path = encoded path (\p -> prim'pathStat p (if follow then 1 else 0) field)

-- The kind of a path, or the number of the failure.
kindOf :: Bool -> FilePath -> IO (Either Int Kind)
kindOf follow path = do
  n <- stat follow 0 path
  return (case n of
    1 -> Right File
    2 -> Right Directory
    3 -> Right Link
    _ -> Left n)

kind :: String -> Bool -> FilePath -> IO Kind
kind loc follow path = do
  k <- kindOf follow path
  case k of
    Right found -> return found
    Left rc -> throwIO (ioErrFromCode loc (Just path) rc)

size :: String -> FilePath -> IO Int
size loc path = stat True 1 path >>= checked loc path

modeOf :: String -> FilePath -> IO Int
modeOf loc path = stat True 2 path >>= checked loc path

-- If the user can read (4), write (2) or run (1) the file.
access :: String -> Int -> FilePath -> IO Bool
access loc way path = do
  rc <- encoded path (\p -> prim'pathAccess p way)
  if rc == -2 || rc == -5 then return False else (== 0) <$> checked loc path rc

run :: (Prim'Bytes -> IO Int) -> String -> FilePath -> IO ()
run act loc path = encoded path act >>= checked loc path >> return ()

createDirectoryWithMode :: FilePath -> Int -> IO ()
createDirectoryWithMode path mode = run (\p -> prim'pathMkdir p mode) "createDirectory" path

unlink, rmdir, changeDirectory :: String -> FilePath -> IO ()
unlink = run prim'pathUnlink
rmdir = run prim'pathRmdir
changeDirectory = run prim'chdir

chmod :: String -> Int -> FilePath -> IO ()
chmod loc mode = run (\p -> prim'pathChmod p mode) loc

-- The failure has the first path.
rename :: String -> FilePath -> FilePath -> IO ()
rename loc from to = encoded from (\a -> encoded to (\b -> prim'pathRename a b)) >>= checked loc from >> return ()

-- The failure has the path of the link.
symlink :: String -> FilePath -> FilePath -> IO ()
symlink loc target link =
  encoded target (\a -> encoded link (\b -> prim'pathSymlink a b)) >>= checked loc link >> return ()

-- The number tells which path failed: less than -200 for the directory of the copy, less than
-- -100 for the copy, and any other for the source.
copy :: FilePath -> FilePath -> IO Int
copy from to = do
  rc <- encoded to (\_ -> return 0)
  if rc < 0
    then return (rc - 100)
    else encoded from (\a -> encoded to (\b -> prim'pathCopy a b))

-- The string that `get` writes into a buffer of the given size. `get` returns the number of bytes
-- that it needs, which can grow between two calls.
stringFrom :: (Prim'Bytes -> Int -> IO Int) -> IO (Either Int String)
stringFrom get = go 4096
  where
    go cap = do
      buf <- prim'bytesNew cap
      n <- get buf cap
      if n < 0
        then return (Left n)
        else if n > cap then go n else return (Right (decodePath buf n))

stringAt :: (Prim'Bytes -> Prim'Bytes -> Int -> IO Int) -> String -> FilePath -> IO String
stringAt get loc path = do
  r <- stringFrom (\buf cap -> encoded path (\p -> get p buf cap))
  either (throwIO . ioErrFromCode loc (Just path)) return r

readlink, realpath :: String -> FilePath -> IO String
readlink = stringAt prim'readlinkInto
realpath = stringAt prim'realpathInto

-- All names of a directory.
entries :: String -> FilePath -> IO [String]
entries loc path = split <$> stringAt prim'dirInto loc path
  where
    split s = case break (== '\NUL') s of
      (name, _ : rest) -> name : split rest
      _ -> []

workingDirectory :: String -> IO String
workingDirectory loc = stringFrom prim'cwdInto >>= either (throwIO . ioErrFromCode loc Nothing) return

homeOfUser :: String -> IO String
homeOfUser loc = stringFrom prim'homeInto >>= either (throwIO . ioErrFromCode loc Nothing) return
