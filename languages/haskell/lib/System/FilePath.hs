-- Made from System/FilePath.hs of filepath 1.5.4.0 by
-- scripts/import-filepath.sh (ADR 0212). Do not edit.
--
-- Copyright   :  (c) Neil Mitchell 2005-2014
-- License     :  BSD3 (see NOTICE)

module System.FilePath(
    FilePath,
    pathSeparator, pathSeparators, isPathSeparator,
    searchPathSeparator, isSearchPathSeparator,
    extSeparator, isExtSeparator,

    splitSearchPath, getSearchPath,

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
) where
import System.FilePath.Posix
