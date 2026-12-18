-- Pure POSIX file path manipulation (ADR 0135).
module System.FilePath
  ( (</>)
  , joinPath
  , splitDirectories
  , takeDirectory
  , takeFileName
  , takeExtension
  ) where

import Prelude

infixr 5 </>

(</>) :: FilePath -> FilePath -> FilePath
a </> b
  | null a = b
  | null b = a
  | head b == '/' = b
  | last a == '/' = a ++ b
  | otherwise = a ++ ('/' : b)

joinPath :: [FilePath] -> FilePath
joinPath [] = ""
joinPath [p] = p
joinPath ("/":ps) = "/" ++ joinPath ps
joinPath (p:ps) = p </> joinPath ps

splitDirectories :: FilePath -> [FilePath]
splitDirectories "" = []
splitDirectories ('/':rest) = "/" : splitNonEmpty rest
splitDirectories p = splitNonEmpty p

splitNonEmpty :: FilePath -> [FilePath]
splitNonEmpty "" = []
splitNonEmpty s =
  let (seg, rest) = break (== '/') s
      rest' = dropWhile (== '/') rest
  in if null seg
       then splitNonEmpty rest'
       else seg : splitNonEmpty rest'

takeDirectory :: FilePath -> FilePath
takeDirectory "" = "."
takeDirectory p =
  let stripped = dropTrailingSlashes p
  in if null stripped
       then "/"
       else case splitLastSlash stripped of
         ("", _) -> "."
         ("/", _) -> "/"
         (dir, _) -> dir

takeFileName :: FilePath -> FilePath
takeFileName p =
  case splitLastSlash p of
    (_, file) -> file

takeExtension :: FilePath -> String
takeExtension p =
  let file = takeFileName p
  in case splitLastDot file of
       Nothing -> ""
       Just ext -> '.' : ext

dropTrailingSlashes :: String -> String
dropTrailingSlashes s = reverse (dropWhile (== '/') (reverse s))

splitLastSlash :: String -> (String, String)
splitLastSlash s =
  let rs = reverse s
  in case break (== '/') rs of
       (_, "") -> ("", s)
       (rfile, ['/']) -> ("/", reverse rfile)
       (rfile, _:rdir) -> (reverse rdir, reverse rfile)

splitLastDot :: String -> Maybe String
splitLastDot s =
  let rs = reverse s
  in case break (== '.') rs of
       (_, "") -> Nothing
       (rext, _) -> Just (reverse rext)
