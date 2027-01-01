-- System.Directory (ADR 0137, ADR 0212). The steps are those of directory 1.3.8.5. An exception
-- has the name of the function that the program called.
module System.Directory
  ( createDirectory
  , createDirectoryIfMissing
  , removeDirectory
  , removeDirectoryRecursive
  , removePathForcibly
  , renameDirectory
  , listDirectory
  , getDirectoryContents
  , getCurrentDirectory
  , setCurrentDirectory
  , withCurrentDirectory
  , getHomeDirectory
  , XdgDirectory (..)
  , getXdgDirectory
  , XdgDirectoryList (..)
  , getXdgDirectoryList
  , getAppUserDataDirectory
  , getUserDocumentsDirectory
  , getTemporaryDirectory
  , removeFile
  , renameFile
  , renamePath
  , copyFile
  , getFileSize
  , canonicalizePath
  , makeAbsolute
  , makeRelativeToCurrentDirectory
  , doesPathExist
  , doesFileExist
  , doesDirectoryExist
  , findExecutable
  , findExecutables
  , findExecutablesInDirectories
  , findFile
  , findFiles
  , findFileWith
  , findFilesWith
  , exeExtension
  , createFileLink
  , createDirectoryLink
  , removeDirectoryLink
  , pathIsSymbolicLink
  , getSymbolicLinkTarget
  , Permissions
  , emptyPermissions
  , readable
  , writable
  , executable
  , searchable
  , setOwnerReadable
  , setOwnerWritable
  , setOwnerExecutable
  , setOwnerSearchable
  , getPermissions
  , setPermissions
  , copyPermissions
  ) where

import Control.Exception (bracket, throwIO)
import Control.Monad (unless, when)
import Data.Bits (complement, (.&.), (.|.))
import Data.Maybe (fromMaybe, listToMaybe)
import GHC.Internal.Exception (IOErrorType (..), IOException (..))
import GHC.Internal.IO (Prim'Bytes, encodePath)
import GHC.Internal.IOError (ioErrFromCode)
import GHC.Internal.Path (Kind (..), Permissions (..), XdgDirectory (..), XdgDirectoryList (..))
import qualified GHC.Internal.Path as P
import System.Environment (lookupEnv)
import System.FilePath.Posix
import System.IO.Error

prim'doesFileExist :: Prim'Bytes -> IO Int
prim'pathIsSymbolicLink :: Prim'Bytes -> IO Int

wrongType :: String -> String -> FilePath -> IO a
wrongType loc description path = throwIO (IOError Nothing InappropriateType loc description Nothing (Just path))

-- Questions about a path -----------------------------------------------------------------

doesFileExist :: FilePath -> IO Bool
doesFileExist path = (== 1) <$> P.encoded path prim'doesFileExist

doesDirectoryExist :: FilePath -> IO Bool
doesDirectoryExist path = (== Right Directory) <$> P.kindOf True path

doesPathExist :: FilePath -> IO Bool
doesPathExist path = either (const False) (const True) <$> P.kindOf True path

pathIsSymbolicLink :: FilePath -> IO Bool
pathIsSymbolicLink path = (== 1) <$> (P.encoded path prim'pathIsSymbolicLink >>= P.checked "pathIsSymbolicLink" path)

getFileSize :: FilePath -> IO Integer
getFileSize path = toInteger <$> P.size "getFileSize" path

getSymbolicLinkTarget :: FilePath -> IO FilePath
getSymbolicLinkTarget = P.readlink "getSymbolicLinkTarget"

-- Permissions ----------------------------------------------------------------------------

emptyPermissions :: Permissions
emptyPermissions = Permissions False False False False

setOwnerReadable, setOwnerWritable, setOwnerExecutable, setOwnerSearchable :: Bool -> Permissions -> Permissions
setOwnerReadable b p = p { readable = b }
setOwnerWritable b p = p { writable = b }
setOwnerExecutable b p = p { executable = b }
setOwnerSearchable b p = p { searchable = b }

emptyToCurDir :: FilePath -> FilePath
emptyToCurDir path = if null path then "." else path

permissionsOf :: String -> FilePath -> IO Permissions
permissionsOf loc path = do
  isDir <- (== Directory) <$> P.kind loc True path
  r <- P.access loc 4 path
  w <- P.access loc 2 path
  x <- P.access loc 1 path
  return (Permissions r w (x && not isDir) (x && isDir))

getPermissions :: FilePath -> IO Permissions
getPermissions path = permissionsOf "getPermissions" (emptyToCurDir path)

setPermissions :: FilePath -> Permissions -> IO ()
setPermissions path0 (Permissions r w e s) = do
  let path = emptyToCurDir path0
  old <- P.modeOf "setPermissions" path
  P.chmod "setPermissions" (bit (e || s) 0o100 (bit w 0o200 (bit r 0o400 old))) path
  where
    bit b n mode = if b then mode .|. n else mode .&. complement n

copyPermissions :: FilePath -> FilePath -> IO ()
copyPermissions src dst = do
  mode <- P.modeOf "copyPermissions" src
  P.chmod "copyPermissions" mode dst

-- Making and removing --------------------------------------------------------------------

createDirectory :: FilePath -> IO ()
createDirectory path = P.createDirectoryWithMode path 0o777

createDirectoryIfMissing :: Bool -> FilePath -> IO ()
createDirectoryIfMissing withParents path0
  | withParents = createDirs parents
  | otherwise = createDirs (take 1 parents)
  where
    parents = reverse (scanl1 (</>) (splitDirectories (simplify path0)))
    createDirs [] = return ()
    createDirs [dir] = createDir dir ioError
    createDirs (dir : dirs) = createDir dir (\_ -> createDirs dirs >> createDir dir ioError)
    createDir dir notExist = do
      r <- tryIOError (createDirectory dir)
      case r of
        Right () -> return ()
        Left e
          | isDoesNotExistError e -> notExist e
          | isAlreadyExistsError e || isPermissionError e -> do
              k <- P.kindOf True dir
              unless (either (const (isAlreadyExistsError e)) (== Directory) k) (ioError e)
          | otherwise -> ioError e

removeDirectory :: FilePath -> IO ()
removeDirectory = P.rmdir "removeDirectory"

removeFile :: FilePath -> IO ()
removeFile = P.unlink "removeFile"

removeDirectoryLink :: FilePath -> IO ()
removeDirectoryLink = P.unlink "removeDirectoryLink"

removeDirectoryRecursive :: FilePath -> IO ()
removeDirectoryRecursive path = do
  k <- P.kind loc False path
  if k == Directory then removeContents path else wrongType loc "not a directory" path
  where
    loc = "removeDirectoryRecursive"
    removeContents dir = do
      names <- listing loc dir
      mapM_ (remove . (dir </>)) names
      P.rmdir loc dir
    remove p = do
      k <- P.kind loc False p
      if k == Directory then removeContents p else P.unlink loc p

-- A failure does not stop the removal of the rest, and the first one is thrown at the end.
removePathForcibly :: FilePath -> IO ()
removePathForcibly path = do
  r <- tryIOError (P.kind loc False path >>= remove)
  case r of
    Left e | not (isDoesNotExistError e) -> ioError e
    _ -> return ()
  where
    loc = "removePathForcibly"
    remove Directory = do
      _ <- tryIOError makeRemovable
      names <- listing loc path
      inOrder (Right ()) ([removePathForcibly (path </> name) | name <- names] ++ [P.rmdir loc path])
    remove _ = P.unlink loc path
    makeRemovable = do
      perms <- getPermissions path
      setPermissions path perms { readable = True, searchable = True, writable = True }
    inOrder r [] = either ioError return r
    inOrder r (m : ms) = do
      next <- tryIOError m
      inOrder (r >> next) ms

-- Links ----------------------------------------------------------------------------------

createFileLink, createDirectoryLink :: FilePath -> FilePath -> IO ()
createFileLink = P.symlink "createFileLink"
createDirectoryLink = P.symlink "createDirectoryLink"

-- Renaming and copying -------------------------------------------------------------------

renamePath :: FilePath -> FilePath -> IO ()
renamePath = P.rename "renamePath"

renameDirectory :: FilePath -> FilePath -> IO ()
renameDirectory from to = do
  k <- P.kind loc True from
  when (k /= Directory) (wrongType loc "not a directory" from)
  P.rename loc from to
  where
    loc = "renameDirectory"

renameFile :: FilePath -> FilePath -> IO ()
renameFile from to = do
  checkNotDir loc from
  P.rename loc from to `catchIOError` \e -> checkNotDir loc to >> ioError e
  where
    loc = "renameFile"

checkNotDir :: String -> FilePath -> IO ()
checkNotDir loc path = do
  k <- P.kindOf False path
  when (k == Right Directory) (wrongType loc "is a directory" path)

copyFile :: FilePath -> FilePath -> IO ()
copyFile from to = do
  rc <- P.copy from to
  case () of
    _ | rc >= 0 -> return ()
      | rc < -200 -> failed (takeDirectory to) (rc + 200)
      | rc < -100 -> checkNotDir "copyFile" to >> failed to (rc + 100)
      | otherwise -> failed from rc
  where
    failed path rc = throwIO (ioErrFromCode "copyFile" (Just path) rc)

-- Directories ----------------------------------------------------------------------------

listing :: String -> FilePath -> IO [FilePath]
listing loc path = filter (\name -> name /= "." && name /= "..") <$> P.entries loc path

getDirectoryContents, listDirectory :: FilePath -> IO [FilePath]
getDirectoryContents = P.entries "getDirectoryContents"
listDirectory = listing "listDirectory"

getCurrentDirectory :: IO FilePath
getCurrentDirectory = P.workingDirectory "getCurrentDirectory"

setCurrentDirectory :: FilePath -> IO ()
setCurrentDirectory = P.changeDirectory "setCurrentDirectory"

withCurrentDirectory :: FilePath -> IO a -> IO a
withCurrentDirectory dir action =
  bracket getCurrentDirectory setCurrentDirectory (\_ -> setCurrentDirectory dir >> action)

-- Paths ----------------------------------------------------------------------------------

simplify :: FilePath -> FilePath
simplify path = if null path then path else normalise path

absolute :: FilePath -> IO FilePath
absolute path
  | isRelative path = (</> path) <$> getCurrentDirectory
  | otherwise = return path

makeAbsolute :: FilePath -> IO FilePath
makeAbsolute path = do
  _ <- encodePath path
  trailing . simplify <$> absolute path
  where
    trailing
      | hasTrailingPathSeparator path = addTrailingPathSeparator
      | otherwise = dropTrailingPathSeparator

makeRelativeToCurrentDirectory :: FilePath -> IO FilePath
makeRelativeToCurrentDirectory path = (`makeRelative` path) <$> getCurrentDirectory

-- The longest start of the path that exists is without links. Each link after it is followed, 64
-- times at the most.
canonicalizePath :: FilePath -> IO FilePath
canonicalizePath path0 = do
  _ <- encodePath path0
  dropTrailingPathSeparator . simplify <$> (absolute path0 >>= attempt (64 :: Int) Nothing)
  where
    attempt n mFallback path = case mFallback of
      Just fallback | n <= 0 -> return fallback
      _ -> fromPrefix (reverse (zip prefixes suffixes))
      where
        segments = splitDirectories path
        prefixes = scanl1 (</>) segments
        suffixes = drop 1 (scanr (</>) "" segments)
        fromPrefix [] = return path
        fromPrefix ((prefix, suffix) : rest) = do
          exists <- doesPathExist prefix
          real <- if exists then tryIOError (P.realpath "canonicalizePath" prefix) else return (Left (userError ""))
          case real of
            Left _ -> fromPrefix rest
            Right p -> further (p </> suffix) p suffix
        further fallback p suffix = case splitDirectories suffix of
          [] -> return fallback
          next : restSuffix -> do
            target <- tryIOError (getSymbolicLinkTarget (p </> next))
            case target of
              Left _ -> return fallback
              Right t -> attempt (n - 1) (Just (fromMaybe fallback mFallback)) (p </> t </> joinPath restSuffix)

-- Finding files --------------------------------------------------------------------------

exeExtension :: String
exeExtension = ""

pathDirectories :: String -> IO [FilePath]
pathDirectories loc = do
  value <- lookupEnv "PATH"
  case value of
    Just dirs -> return (splitSearchPath dirs)
    Nothing -> throwIO (IOError Nothing DoesNotExistError loc "env var \"PATH\" not found" Nothing Nothing)

isExecutable :: FilePath -> IO Bool
isExecutable file = executable <$> getPermissions file

findExecutable :: String -> IO (Maybe FilePath)
findExecutable binary = do
  dirs <- pathDirectories "findExecutable"
  findFileWith isExecutable dirs (binary <.> exeExtension)

findExecutables :: String -> IO [FilePath]
findExecutables binary = do
  dirs <- pathDirectories "findExecutables"
  findExecutablesInDirectories dirs binary

findExecutablesInDirectories :: [FilePath] -> String -> IO [FilePath]
findExecutablesInDirectories dirs binary = findFilesWith isExecutable dirs (binary <.> exeExtension)

findFile :: [FilePath] -> String -> IO (Maybe FilePath)
findFile = findFileWith (\_ -> return True)

findFiles :: [FilePath] -> String -> IO [FilePath]
findFiles = findFilesWith (\_ -> return True)

findFileWith :: (FilePath -> IO Bool) -> [FilePath] -> String -> IO (Maybe FilePath)
findFileWith f dirs name = listToMaybe <$> found True f dirs name

findFilesWith :: (FilePath -> IO Bool) -> [FilePath] -> String -> IO [FilePath]
findFilesWith = found False

-- With `one`, no directory after the first match is read.
found :: Bool -> (FilePath -> IO Bool) -> [FilePath] -> String -> IO [FilePath]
found one f dirs name = go (if isAbsolute name then [""] else dirs)
  where
    go [] = return []
    go (d : ds) = do
      let p = d </> name
      isFile <- doesFileExist p
      ok <- if isFile then f p else return False
      if not ok then go ds else if one then return [p] else (p :) <$> go ds

-- The directories of the user ------------------------------------------------------------

getHomeDirectory :: IO FilePath
getHomeDirectory = do
  value <- lookupEnv "HOME"
  case value of
    Just home | not (null home) -> return home
    _ -> P.homeOfUser "getHomeDirectory"

getUserDocumentsDirectory :: IO FilePath
getUserDocumentsDirectory = getHomeDirectory

getAppUserDataDirectory :: FilePath -> IO FilePath
getAppUserDataDirectory app = (++ ("/." ++ app)) <$> getHomeDirectory

getTemporaryDirectory :: IO FilePath
getTemporaryDirectory = do
  value <- lookupEnv "TMPDIR"
  return (case value of
    Just dir | not (null dir) -> dir
    _ -> "/tmp")

getXdgDirectory :: XdgDirectory -> FilePath -> IO FilePath
getXdgDirectory dir suffix = do
  _ <- encodePath suffix
  value <- lookupEnv variable
  base <- case value of
    Just path | isAbsolute path -> return path
    _ -> (</> inHome) <$> getHomeDirectory
  return (simplify (base </> suffix))
  where
    (variable, inHome) = case dir of
      XdgData -> ("XDG_DATA_HOME", ".local/share")
      XdgConfig -> ("XDG_CONFIG_HOME", ".config")
      XdgCache -> ("XDG_CACHE_HOME", ".cache")
      XdgState -> ("XDG_STATE_HOME", ".local/state")

getXdgDirectoryList :: XdgDirectoryList -> IO [FilePath]
getXdgDirectoryList dirs = maybe standard splitSearchPath <$> lookupEnv variable
  where
    (variable, standard) = case dirs of
      XdgDataDirs -> ("XDG_DATA_DIRS", ["/usr/local/share/", "/usr/share/"])
      XdgConfigDirs -> ("XDG_CONFIG_DIRS", ["/etc/xdg"])
