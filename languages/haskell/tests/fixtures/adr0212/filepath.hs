-- Every function of System.FilePath but getSearchPath, on 32 paths and on their pairs.
module Main (main) where

import System.FilePath

paths :: [FilePath]
paths =
  [ "", "/", "//", "///", ".", "..", "a", "a/", "a//", "a/b", "a/b/", "a//b", "/a", "//a", "/a/b"
  , "/ab", "./a", "a/./b", "a/../b", ".b", "a.", "a.b", "a.b/c", "a.b.c", "a/.b.c/", "C:\\a", "c:a"
  , "\\\\s\\d\\e", "\\\\?\\C:\\a.b", "nul.txt", "a b:c;d", "\955/\1078.\26085"
  ]

one :: FilePath -> String
one p = unwords
  [ show p, show (splitExtension p), show (takeExtension p), show (dropExtension p)
  , show (hasExtension p), show (splitExtensions p), show (dropExtensions p)
  , show (takeExtensions p), show (splitFileName p), show (takeFileName p)
  , show (dropFileName p), show (takeBaseName p), show (takeDirectory p), show (splitPath p)
  , show (splitDirectories p), show (splitDrive p), show (takeDrive p), show (hasDrive p)
  , show (dropDrive p), show (isDrive p), show (hasTrailingPathSeparator p)
  , show (addTrailingPathSeparator p), show (dropTrailingPathSeparator p), show (normalise p)
  , show (isRelative p), show (isAbsolute p), show (isValid p), show (makeValid p)
  , show (splitSearchPath p)
  ]

two :: FilePath -> FilePath -> String
two p q = unwords
  [ show (p </> q), show (p <.> q), show (p -<.> q), show (joinPath [p, q])
  , show (joinDrive p q), show (makeRelative p q), show (replaceExtensions p q)
  , show (replaceFileName p q), show (replaceBaseName p q), show (replaceDirectory p q)
  , show (isExtensionOf p q), show (stripExtension p q), show (equalFilePath p q)
  ]

main :: IO ()
main = do
  print (pathSeparator, pathSeparators, map isPathSeparator "/\\:;")
  print (searchPathSeparator, map isSearchPathSeparator "/\\:;")
  print (extSeparator, isExtSeparator '.')
  print (joinPath [], joinPath ["/", "/", "a"], "a" </> "b" <.> "c")
  print (combine "a" "/b", addExtension "a" "b", replaceExtension "a.b" "c")
  mapM_ (putStrLn . one) paths
  mapM_ putStrLn [two p q | p <- paths, q <- paths]
