-- Made from System/FilePath/Internal.hs of filepath 1.5.4.0 by
-- scripts/import-filepath.sh (ADR 0212). Do not edit.
--
-- Copyright   :  (c) Neil Mitchell 2005-2014
-- License     :  BSD3 (see NOTICE)

{-# LANGUAGE PatternGuards #-}
{-# LANGUAGE TypeApplications #-}
{-# LANGUAGE MultiWayIf #-}
module System.FilePath.Windows
    (
    FilePath,
    pathSeparator, pathSeparators, isPathSeparator,
    searchPathSeparator, isSearchPathSeparator,
    extSeparator, isExtSeparator,
    splitSearchPath,
    getSearchPath,
    splitExtension,
    takeExtension, replaceExtension, (-<.>), dropExtension, addExtension, hasExtension, (<.>),
    splitExtensions, dropExtensions, takeExtensions, replaceExtensions, isExtensionOf,
    stripExtension,
    splitFileName,
    takeFileName, replaceFileName, dropFileName,
    takeBaseName, replaceBaseName,
    takeDirectory, replaceDirectory,
    combine, (</>),
    splitPath, joinPath, splitDirectories,
    splitDrive, joinDrive,
    takeDrive, hasDrive, dropDrive, isDrive,
    hasTrailingPathSeparator,
    addTrailingPathSeparator,
    dropTrailingPathSeparator,
    normalise, equalFilePath,
    makeRelative,
    isRelative, isAbsolute,
    isValid, makeValid
    )
    where
import Prelude (Char, Bool(..), Maybe(..), (.), (&&), (<=), not, fst, maybe, (||), (==), ($), otherwise, fmap, mempty, (>=), (/=), (++), snd)
import Data.Bifunctor (first)
import Data.Semigroup ((<>))
import qualified Prelude as P
import Data.Maybe(fromMaybe, isJust)
import qualified Data.List as L
import Data.String (fromString)
import System.Environment(getEnv)
import Prelude (String, map, FilePath, Eq, IO, id, last, init, reverse, dropWhile, null, break, take, all, elem, any, span)
import Data.Char(toLower, toUpper, isAsciiLower, isAsciiUpper)
import Data.List(stripPrefix, isSuffixOf, uncons, dropWhileEnd)
infixr 7  <.>, -<.>
infixr 5  </>
isPosix :: Bool
isPosix = not isWindows
isWindows :: Bool
isWindows = True
pathSeparator :: Char
pathSeparator = if isWindows then _backslash else _slash
pathSeparators :: [Char]
pathSeparators = if isWindows then [_backslash, _slash] else [_slash]
isPathSeparator :: Char -> Bool
isPathSeparator c
  | c == _slash = True
  | c == _backslash = isWindows
  | otherwise = False
searchPathSeparator :: Char
searchPathSeparator = if isWindows then _semicolon else _colon
isSearchPathSeparator :: Char -> Bool
isSearchPathSeparator = (== searchPathSeparator)
extSeparator :: Char
extSeparator = _period
isExtSeparator :: Char -> Bool
isExtSeparator = (== extSeparator)
splitSearchPath :: String -> [FilePath]
splitSearchPath = f
    where
    f xs = let (pre, post) = break isSearchPathSeparator xs
           in case uncons post of
             Nothing     -> g pre
             Just (_, t) -> g pre ++ f t
    g x = case uncons x of
      Nothing -> [singleton _period | isPosix]
      Just (h, t)
        | h == _quotedbl
        , (Just _) <- uncons t -- >= 2
        , isWindows
        , (Just (i, l)) <- unsnoc t
        , l == _quotedbl -> [i]
        | otherwise -> [x]
getSearchPath :: IO [FilePath]
getSearchPath = fmap splitSearchPath (getEnv "PATH")
splitExtension :: FilePath -> (String, String)
splitExtension x
  | null nameDot = (x, mempty)
  | isWindows && null (dropDrive nameDot) = (x, mempty)
  | any isPathSeparator ext = (x, mempty)
  | otherwise = (init nameDot, extSeparator `cons` ext)
  where
    (nameDot, ext) = breakEnd isExtSeparator x
takeExtension :: FilePath -> String
takeExtension = snd . splitExtension
(-<.>) :: FilePath -> String -> FilePath
(-<.>) = replaceExtension
replaceExtension :: FilePath -> String -> FilePath
replaceExtension x y = dropExtension x <.> y
(<.>) :: FilePath -> String -> FilePath
(<.>) = addExtension
dropExtension :: FilePath -> FilePath
dropExtension = fst . splitExtension
addExtension :: FilePath -> String -> FilePath
addExtension file xs = case uncons xs of
  Nothing -> file
  Just (x, _) -> joinDrive a res
    where
        res = if isExtSeparator x then b <> xs
              else b <> (extSeparator `cons` xs)
        (a,b) = splitDrive file
hasExtension :: FilePath -> Bool
hasExtension = any isExtSeparator . takeFileName
isExtensionOf :: String -> FilePath -> Bool
isExtensionOf ext = \fp -> case uncons ext of
  Just (x, _)
    | x == _period -> isSuffixOf ext . takeExtensions $ fp
  _ -> isSuffixOf (_period `cons` ext) . takeExtensions $ fp
stripExtension :: String -> FilePath -> Maybe FilePath
stripExtension ext path = case uncons ext of
  Just (x, _) -> let dotExt = if isExtSeparator x then ext else _period `cons` ext
                 in stripSuffix dotExt path
  Nothing -> Just path
splitExtensions :: FilePath -> (FilePath, String)
splitExtensions x = (a <> c, d)
    where
        (a,b) = splitFileName_ x
        (c,d) = break isExtSeparator b
dropExtensions :: FilePath -> FilePath
dropExtensions = fst . splitExtensions
takeExtensions :: FilePath -> String
takeExtensions = snd . splitExtensions
replaceExtensions :: FilePath -> String -> FilePath
replaceExtensions x y = dropExtensions x <.> y
isLetter :: Char -> Bool
isLetter x = isAsciiLower x || isAsciiUpper x
splitDrive :: FilePath -> (FilePath, FilePath)
splitDrive x | isPosix = span (== _slash) x
splitDrive x | Just y <- readDriveLetter x = y
splitDrive x | Just y <- readDriveUNC x = y
splitDrive x | Just y <- readDriveShare x = y
splitDrive x = (mempty, x)
addSlash :: FilePath -> FilePath -> (FilePath, FilePath)
addSlash a xs = (a <> c, d)
    where (c, d) = span isPathSeparator xs
readDriveUNC :: FilePath -> Maybe (FilePath, FilePath)
readDriveUNC bs = case unpack bs of
  (s1:s2:q:s3:xs)
    | q == _question && L.all isPathSeparator [s1,s2,s3] ->
      case L.map toUpper xs of
          (u:n:c:s4:_)
            | u == _U && n == _N && c == _C && isPathSeparator s4 ->
              let (a,b) = readDriveShareName (pack (L.drop 4 xs))
              in Just (pack (s1:s2:_question:s3:L.take 4 xs) <> a, b)
          _ -> case readDriveLetter (pack xs) of
                   Just (a,b) -> Just (pack [s1,s2,_question,s3] <> a, b)
                   Nothing -> Nothing
  _ -> Nothing
readDriveLetter :: String -> Maybe (FilePath, FilePath)
readDriveLetter bs = case uncons2 bs of
  Nothing -> Nothing
  Just (x, c, ys)
    | isLetter x, c == _colon -> Just $ case uncons ys of
      Just (y, _)
        | isPathSeparator y -> addSlash (pack [x,_colon]) ys
      _ -> (pack [x,_colon], ys)
    | otherwise -> Nothing
readDriveShare :: String -> Maybe (FilePath, FilePath)
readDriveShare bs = case unpack bs of
  (s1:s2:xs) | isPathSeparator s1 && isPathSeparator s2 ->
    let (a, b) = readDriveShareName (pack xs)
    in Just (s1 `cons` (s2 `cons` a), b)
  _ -> Nothing
readDriveShareName :: String -> (FilePath, FilePath)
readDriveShareName name = addSlash a b
    where (a,b) = break isPathSeparator name
joinDrive :: FilePath -> FilePath -> FilePath
joinDrive = combineAlways
takeDrive :: FilePath -> FilePath
takeDrive = fst . splitDrive
dropDrive :: FilePath -> FilePath
dropDrive = snd . splitDrive
hasDrive :: FilePath -> Bool
hasDrive = not . null . takeDrive
isDrive :: FilePath -> Bool
isDrive x = not (null x) && null (dropDrive x)
splitFileName :: FilePath -> (String, String)
splitFileName x = if null path
    then (dotSlash, file)
    else (path, file)
  where
    (path, file) = splitFileName_ x
    dotSlash = _period `cons` singleton _slash
splitFileName_ :: FilePath -> (String, String)
splitFileName_ fp
  | isWindows
  , null dirSlash
  = fromMaybe (mempty, fp) (readDriveLetter fp)
  | isWindows
  = case uncons2 dirSlash of
    Just (s1, s2, bs')
      | isPathSeparator s1
      , null bs' || maybe False isIncompleteUNC (readDriveUNC dirSlash)
      -> (fp, mempty)
      | isPathSeparator s1
      , isPathSeparator s2
      , Just (s3, s4, bs'') <- uncons2 bs'
      , s3 == _question
      , isPathSeparator s4
      , null bs''
      , Just (drive, rest) <- readDriveLetter file
      -> (dirSlash <> drive, rest)
    _ -> (dirSlash, file)
  | otherwise
    = (dirSlash, file)
  where
    (dirSlash, file) = breakEnd isPathSeparator fp
    dropExcessTrailingPathSeparators x
      | hasTrailingPathSeparator x
      , let x' = dropWhileEnd isPathSeparator x
      , otherwise = if | null x' -> singleton (last x)
                       | otherwise -> addTrailingPathSeparator x'
      | otherwise = x
    isIncompleteUNC (pref, suff) = null suff && not (hasPenultimateColon pref)
    hasPenultimateColon pref
      | hasTrailingPathSeparator pref
      = maybe False (maybe False ((== _colon) . snd) . unsnoc . fst) . unsnoc . dropExcessTrailingPathSeparators $ pref
      | otherwise = False
replaceFileName :: FilePath -> String -> FilePath
replaceFileName x y = a </> y where (a,_) = splitFileName_ x
dropFileName :: FilePath -> FilePath
dropFileName = fst . splitFileName
takeFileName :: FilePath -> FilePath
takeFileName = snd . splitFileName
takeBaseName :: FilePath -> String
takeBaseName = dropExtension . takeFileName
replaceBaseName :: FilePath -> String -> FilePath
replaceBaseName pth nam = combineAlways a (nam <.> ext)
    where
        (a,b) = splitFileName_ pth
        ext = takeExtension b
hasTrailingPathSeparator :: FilePath -> Bool
hasTrailingPathSeparator x
  | null x = False
  | otherwise = isPathSeparator $ last x
hasLeadingPathSeparator :: FilePath -> Bool
hasLeadingPathSeparator = maybe False (isPathSeparator . fst) . uncons
addTrailingPathSeparator :: FilePath -> FilePath
addTrailingPathSeparator x = if hasTrailingPathSeparator x then x else x <> singleton pathSeparator
dropTrailingPathSeparator :: FilePath -> FilePath
dropTrailingPathSeparator x =
    if hasTrailingPathSeparator x && not (isDrive x)
    then let x' = dropWhileEnd isPathSeparator x
         in if null x' then singleton (last x) else x'
    else x
takeDirectory :: FilePath -> FilePath
takeDirectory = dropTrailingPathSeparator . dropFileName
replaceDirectory :: FilePath -> String -> FilePath
replaceDirectory x dir = combineAlways dir (takeFileName x)
combine :: FilePath -> FilePath -> FilePath
combine a b | hasLeadingPathSeparator b || hasDrive b = b
            | otherwise = combineAlways a b
combineAlways :: FilePath -> FilePath -> FilePath
combineAlways a b | null a = b
                  | null b = a
                  | hasTrailingPathSeparator a = a <> b
                  | otherwise = case unpack a of
                      [a1, a2] | isWindows
                               , isLetter a1
                               , a2 == _colon -> a <> b
                      _ -> a <> (pathSeparator `cons` b)
(</>) :: FilePath -> FilePath -> FilePath
(</>) = combine
splitPath :: FilePath -> [FilePath]
splitPath x = [drive | not (null drive)] ++ f path
    where
        (drive, path) = splitDrive x
        f y
          | null y = []
          | otherwise = (a <> c) : f d
            where
                (a,b) = break isPathSeparator y
                (c,d) = span  isPathSeparator b
splitDirectories :: FilePath -> [FilePath]
splitDirectories = L.map dropTrailingPathSeparator . splitPath
joinPath :: [FilePath] -> FilePath
joinPath = P.foldr combine mempty
equalFilePath :: FilePath -> FilePath -> Bool
equalFilePath a b = f a == f b
    where
        f x | isWindows = dropTrailingPathSeparator $ map toLower $ normalise x
            | otherwise = dropTrailingPathSeparator $ normalise x
makeRelative :: FilePath -> FilePath -> FilePath
makeRelative root path
  | equalFilePath root path = singleton _period
  | takeAbs root /= takeAbs path = path
  | otherwise = f (dropAbs root) (dropAbs path)
  where
    f x y
      | null x = dropWhile isPathSeparator y
      | otherwise = let (x1,x2) = g x
                        (y1,y2) = g y
                    in if equalFilePath x1 y1 then f x2 y2 else path
    g x = (dropWhile isPathSeparator a, dropWhile isPathSeparator b)
      where (a, b) = break isPathSeparator $ dropWhile isPathSeparator x
    dropAbs x
      | Just (hd, tl) <- uncons x
      , isPathSeparator hd
      , not (hasDrive x)
      = tl
      | otherwise
      = dropDrive x
    takeAbs x
      | Just (hd, _) <- uncons x
      , isPathSeparator hd
      , not (hasDrive x)
      = singleton pathSeparator
      | otherwise
      = map (\y -> if isPathSeparator y then pathSeparator else toLower y) $ takeDrive x
normalise :: FilePath -> FilePath
normalise filepath =
  result <>
  (if addPathSeparator
       then singleton pathSeparator
       else mempty)
  where
    (drv,pth) = splitDrive filepath
    result = joinDrive' (normaliseDrive drv) (f pth)
    joinDrive' d p
      = if null d && null p
           then singleton _period
           else joinDrive d p
    addPathSeparator = isDirPath pth
      && not (hasTrailingPathSeparator result)
      && not (isRelativeDrive drv)
    isDirPath xs = hasTrailingPathSeparator xs
        || not (null xs) && last xs == _period
           && hasTrailingPathSeparator (init xs)
    f = joinPath . dropDots . propSep . splitDirectories
    propSep (x:xs)
      | all isPathSeparator x = singleton pathSeparator : xs
      | otherwise                   = x : xs
    propSep [] = []
    dropDots = L.filter (singleton _period /=)
normaliseDrive :: FilePath -> FilePath
normaliseDrive bs
  | null bs = mempty
  | isPosix = pack [pathSeparator]
  | Just (drv, _) <- readDriveLetter x2
                  = case unpack drv of
                      (x:_:[]) -> pack [toUpper x, _colon]
                      (x:_) -> pack [toUpper x, _colon, pathSeparator]
                      _ -> P.error "impossible"
  | otherwise = x2
    where
        x2 = map repSlash bs
        repSlash x = if isPathSeparator x then pathSeparator else x
isBadCHARacter :: Char -> Bool
isBadCHARacter x = x >= _nul && x <= _US
  || x `L.elem`
      [ _less
      , _greater
      , _colon
      , _quotedbl
      , _bar
      , _question
      , _asterisk
      ]
badElements :: [FilePath]
badElements = fmap fromString
    ["CON","PRN","AUX","NUL","CLOCK$"
    ,"COM1","COM2","COM3","COM4","COM5","COM6","COM7","COM8","COM9"
    ,"LPT1","LPT2","LPT3","LPT4","LPT5","LPT6","LPT7","LPT8","LPT9"]
isValid :: FilePath -> Bool
isValid path
  | null path = False
  | _nul `elem` path = False
  | isPosix = True
  | otherwise =
      not (any isBadCHARacter x2) &&
      not (L.any f $ splitDirectories x2) &&
      not (isJust (readDriveShare x1) && all isPathSeparator x1) &&
      not (isJust (readDriveUNC x1) && not (hasTrailingPathSeparator x1))
    where
      (x1,x2) = splitDrive path
      f x = map toUpper (dropWhileEnd (== _space) $ dropExtensions x) `L.elem` badElements
makeValid :: FilePath -> FilePath
makeValid path
  | null path = singleton _underscore
  | isPosix = map (\x -> if x == _nul then _underscore else x) path
  | isJust (readDriveShare drv) && all isPathSeparator drv = take 2 drv <> fromString "drive"
  | isJust (readDriveUNC drv) && not (hasTrailingPathSeparator drv) =
      makeValid (drv <> (pathSeparator `cons` pth))
  | otherwise = joinDrive drv $ validElements $ validCHARs pth
  where
    (drv,pth) = splitDrive path
    validCHARs = map f
    f x = if isBadCHARacter x then _underscore else x
    validElements = joinPath . fmap g . splitPath
    g x = h a <> b
        where (a,b) = break isPathSeparator x
    h x = if map toUpper (dropWhileEnd (== _space) a) `L.elem` badElements then snoc a _underscore  <.> b else x
        where (a,b) = splitExtensions x
isRelative :: FilePath -> Bool
isRelative x = null drive || isRelativeDrive drive
    where drive = takeDrive x
isRelativeDrive :: String -> Bool
isRelativeDrive x =
    maybe False (not . hasTrailingPathSeparator . fst) (readDriveLetter x)
isAbsolute :: FilePath -> Bool
isAbsolute = not . isRelative
spanEnd :: (a -> Bool) -> [a] -> ([a], [a])
spanEnd p = L.foldr (\x (pref, suff) -> if null pref && p x then (pref, x : suff) else (x : pref, suff)) ([], [])
breakEnd :: (a -> Bool) -> [a] -> ([a], [a])
breakEnd p = spanEnd (not . p)
stripSuffix :: Eq a => [a] -> [a] -> Maybe [a]
stripSuffix xs ys = reverse P.<$> stripPrefix (reverse xs) (reverse ys)
cons :: a -> [a] -> [a]
cons = (:)
unsnoc :: [a] -> Maybe ([a], a)
unsnoc = L.foldr (\x -> Just . maybe ([], x) (first (x :))) Nothing
uncons2 :: [a] -> Maybe (a, a, [a])
uncons2 [] = Nothing
uncons2 [_] = Nothing
uncons2 (x : y : zs) = Just (x, y, zs)
_period, _quotedbl, _backslash, _slash, _question, _U, _N, _C, _colon, _semicolon, _US, _less, _greater, _bar, _asterisk, _nul, _space, _underscore :: Char
_period = '.'
_quotedbl = '"'
_slash = '/'
_backslash = '\\'
_question = '?'
_colon = ':'
_semicolon = ';'
_U = 'U'
_N = 'N'
_C = 'C'
_US = '\US'
_less = '<'
_greater = '>'
_bar = '|'
_asterisk = '*'
_nul = '\NUL'
_space = ' '
_underscore = '_'
singleton :: Char -> String
singleton c = [c]
pack :: String -> String
pack = id
unpack :: String -> String
unpack = id
snoc :: String -> Char -> String
snoc str = \c -> str <> [c]
