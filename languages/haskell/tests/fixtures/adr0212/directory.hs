-- The functions of System.Directory. The program runs in an empty directory, with HOME=/h,
-- TMPDIR=/x, PATH=d::d/nope and an umask of 022.
import Control.Exception (IOException, try)
import Control.Monad (forM_, unless)
import qualified Data.ByteString as BS
import Data.List (isInfixOf, isPrefixOf, sort)
import System.Directory
import System.FilePath (getSearchPath, (</>))
import qualified System.Posix.Directory as Posix

kinds :: [String]
kinds =
  [ "does not exist", "permission denied", "unsupported operation", "already exists", "resource busy"
  , "resource exhausted", "inappropriate type", "unsatisfied constraints", "invalid argument" ]

kindOf :: IOException -> String
kindOf e = case filter (`isInfixOf` show e) kinds of
  k : _ -> k
  [] -> show e

-- The kind of the failure, and its path.
failure :: String -> IO a -> IO ()
failure name act = do
  r <- try act
  putStrLn (name ++ ": " ++ case r of
    Left e -> kindOf e ++ ", " ++ takeWhile (/= ':') (show e)
    Right _ -> "no failure")

-- The kind alone, where GHC has another path or none.
kindOnly :: String -> IO a -> IO ()
kindOnly name act = do
  r <- try act
  putStrLn (name ++ ": " ++ either kindOf (const "no failure") r)

say :: Show a => String -> IO a -> IO ()
say name act = act >>= \x -> putStrLn (name ++ ": " ++ show x)

file :: FilePath -> IO ()
file path = BS.writeFile path (BS.pack [104, 105])

surrogate :: String
surrogate = [toEnum 0xD800]

main :: IO ()
main = do
  here <- getCurrentDirectory
  let relative p = if here `isPrefixOf` p then "." ++ drop (length here) p else p
  createDirectory "d"
  file "f"
  createDirectoryLink "d" "dl"
  createFileLink "f" "fl"
  createFileLink "gone" "broken"
  createFileLink "self" "self"
  createDirectory "locked"
  createDirectory "locked/in"
  file "locked/f"
  setPermissions "locked" emptyPermissions
  let paths = ["d", "d/", "dl", "f", "f/", "fl", "f/x", "broken", "self", "", "d\0", "nope", "locked/in", "locked/f"]
  forM_ paths $ \p -> do
    r <- (,,) <$> doesDirectoryExist p <*> doesFileExist p <*> doesPathExist p
    putStrLn (show p ++ ": " ++ show r)
  forM_ (filter (/= "d\0") paths) $ \p -> failure ("link " ++ show p) (pathIsSymbolicLink p >>= print)
  kindOnly "link NUL" (pathIsSymbolicLink "d\0")
  kindOnly "doesDirectoryExist surrogate" (doesDirectoryExist surrogate)
  kindOnly "doesFileExist surrogate" (doesFileExist surrogate)
  kindOnly "doesPathExist surrogate" (doesPathExist surrogate)
  say "permissions" (mapM getPermissions ["d", "f", "locked", "dl", ""])
  failure "getPermissions" (getPermissions "nope")
  failure "listDirectory missing" (listDirectory "nope")
  failure "listDirectory file" (listDirectory "f")
  failure "listDirectory locked" (listDirectory "locked")
  say "listDirectory" (sort <$> listDirectory ".")
  say "empty" (listDirectory "d")
  say "contents" (sort <$> getDirectoryContents "d")
  -- Making
  failure "createDirectory again" (createDirectory "d")
  failure "createDirectory parent" (createDirectory "p/q")
  failure "createDirectory empty" (createDirectory "")
  failure "createDirectory long" (createDirectory (replicate 300 'n'))
  kindOnly "createDirectory NUL" (createDirectory "a\0b")
  createDirectoryIfMissing True "a/b/c"
  createDirectoryIfMissing True "a/b/c"
  createDirectoryIfMissing True "dl"
  createDirectoryIfMissing True ""
  createDirectoryIfMissing True "k/../m"
  say "k and m" (mapM doesDirectoryExist ["k", "m", "a/b/c"])
  failure "createDirectoryIfMissing False" (createDirectoryIfMissing False "q/r")
  failure "createDirectoryIfMissing file" (createDirectoryIfMissing True "f")
  failure "createDirectoryIfMissing in file" (createDirectoryIfMissing True "f/x")
  Posix.createDirectory "posix" 0o700
  failure "posix" (Posix.createDirectory "posix" 0o700)
  print (0o700 + 1 == (fromIntegral (449 :: Int) `asTypeOf` 0o700 :: Integer))
  -- Renaming
  file "g"
  file "h"
  kindOnly "renameFile missing" (renameFile "nope" "h")
  failure "renameFile to directory" (renameFile "g" "d")
  failure "renameFile from directory" (renameFile "d" "z")
  renameFile "g" "h"
  say "renamed" (mapM doesFileExist ["g", "h"])
  failure "renameDirectory file" (renameDirectory "f" "z")
  renameDirectory "posix" "posix2"
  renamePath "posix2" "posix"
  -- Removing
  failure "removeFile" (removeFile "nope")
  failure "removeDirectory full" (removeDirectory "a")
  failure "removeDirectory file" (removeDirectory "f")
  removeFile "h"
  removeDirectory "k" `orElse` pure ()
  removeDirectory "m"
  createDirectoryIfMissing True "t/u/v"
  createDirectoryLink "../d" "t/out"
  file "d/keep"
  file "t/u/x"
  removeDirectoryRecursive "t"
  say "kept" (mapM doesPathExist ["t", "d/keep"])
  failure "removeDirectoryRecursive file" (removeDirectoryRecursive "f")
  failure "removeDirectoryRecursive link" (removeDirectoryRecursive "dl")
  createDirectoryIfMissing True "t/u/v"
  createDirectoryLink "../d" "t/out"
  createDirectoryLink "d" "outer"
  file "t/u/x"
  setPermissions "t/u/v" emptyPermissions
  setPermissions "t/u" emptyPermissions
  removePathForcibly "t"
  removePathForcibly "nope"
  removePathForcibly "outer"
  removeDirectoryLink "dl"
  removePathForcibly "locked"
  say "kept" (mapM doesPathExist ["t", "outer", "locked", "d/keep"])
  -- Paths
  createDirectoryLink "d" "dl"
  forM_ ["./d/../d/", "nope/a/../b", "", "self", "dl/keep", "dl/no/../x", "broken", "broken/y", "f/", "/", "a//b/./c"] $ \p ->
    say ("canonicalizePath " ++ show p) (relative <$> canonicalizePath p)
  say "canonicalizePath NUL" (relative <$> canonicalizePath "a\0b")
  kindOnly "canonicalizePath surrogate" (canonicalizePath surrogate)
  forM_ ["./d/../d/", "/a/./b", "", "x", ".", "a//b/"] $ \p -> say ("makeAbsolute " ++ show p) (relative <$> makeAbsolute p)
  say "makeRelativeToCurrentDirectory" (mapM makeRelativeToCurrentDirectory [here </> "a", here, "/zz", "b"])
  say "in d" (withCurrentDirectory "d" (relative <$> getCurrentDirectory))
  say "back" (relative <$> getCurrentDirectory)
  failure "setCurrentDirectory missing" (setCurrentDirectory "nope")
  failure "setCurrentDirectory file" (setCurrentDirectory "f")
  -- Programs
  file "d/x"
  file "x"
  file "d/plain"
  p <- getPermissions "d/x"
  setPermissions "d/x" (setOwnerExecutable True p)
  setPermissions "x" (setOwnerExecutable True p)
  say "getSearchPath" getSearchPath
  say "findExecutable" (mapM findExecutable ["x", "plain", "nope", "", "./nope", "/bin/sh"])
  say "findExecutables" (findExecutables "x")
  say "findExecutablesInDirectories" (findExecutablesInDirectories [".", "d"] "x")
  say "findFile" (findFile ["nope", "d", "."] "x")
  say "findFiles" (findFiles ["nope", "d", "."] "x")
  say "findFileWith" (findFileWith (\q -> executable <$> getPermissions q) ["d", "."] "plain")
  say "findFilesWith" (findFilesWith (\q -> executable <$> getPermissions q) ["d", "."] "x")
  -- Copying
  copyFile "d/x" "copied"
  say "copied" ((,) <$> getPermissions "copied" <*> BS.readFile "copied")
  createFileLink "f" "cl"
  copyFile "d/x" "cl"
  say "link replaced" ((,) <$> pathIsSymbolicLink "cl" <*> pathIsSymbolicLink "fl")
  failure "copyFile missing" (copyFile "nope" "f")
  failure "copyFile to directory" (copyFile "f" "d")
  failure "copyFile parent" (copyFile "f" "n/o")
  kindOnly "copyFile from directory" (copyFile "d" "f2")
  say "f is the same" (BS.readFile "f")
  BS.writeFile "big" (BS.replicate 200000 7)
  copyFile "big" "big2"
  say "big" ((,) <$> getFileSize "big2" <*> ((==) <$> BS.readFile "big" <*> BS.readFile "big2"))
  copyPermissions "d/x" "f"
  say "copyPermissions" (getPermissions "f")
  failure "copyPermissions" (copyPermissions "nope" "f")
  say "getFileSize" (getFileSize "f")
  failure "getFileSize" (getFileSize "nope")
  say "getSymbolicLinkTarget" (mapM getSymbolicLinkTarget ["dl", "broken"])
  failure "getSymbolicLinkTarget file" (getSymbolicLinkTarget "f")
  failure "getSymbolicLinkTarget missing" (getSymbolicLinkTarget "nope")
  failure "removeDirectoryLink missing" (removeDirectoryLink "nope")
  kindOnly "createFileLink again" (createFileLink "f" "fl")
  -- The user
  say "home" getHomeDirectory
  say "temporary" getTemporaryDirectory
  say "xdg" (mapM (`getXdgDirectory` "app") [minBound .. maxBound])
  say "xdg empty" (getXdgDirectory XdgData "")
  say "xdg lists" (mapM getXdgDirectoryList [XdgDataDirs, XdgConfigDirs])
  say "app" (getAppUserDataDirectory "app")
  say "documents" getUserDocumentsDirectory
  createDirectory "many"
  forM_ [1 .. 1000 :: Int] $ \i -> file ("many/" ++ show i ++ "-" ++ replicate 20 'é')
  say "many" ((,) <$> (length <$> listDirectory "many") <*> (length . filter (elem 'é') <$> listDirectory "many"))
  say "left" (sort <$> listDirectory ".")
  where
    orElse act other = do
      r <- try act
      case r of
        Left e -> unless (kindOf e == "does not exist") (print (e :: IOException)) >> other
        Right () -> pure ()
