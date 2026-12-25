-- Data.Version (ADR 0215), from ghc-internal 9.1003.0. The instance of Read is in
-- GHC.Internal.Read.Version.
module Data.Version
  ( Version (..)
  , showVersion
  , parseVersion
  , makeVersion
  ) where

import Data.Char (isAlphaNum, isDigit)
import Data.List (intersperse, sort)
import Prelude
import Text.ParserCombinators.ReadP (ReadP, char, many, munch1, sepBy1)

data Version =
  Version { versionBranch :: [Int],
            versionTags :: [String]
          }
  deriving Show

instance Eq Version where
  v1 == v2  =  versionBranch v1 == versionBranch v2
                && sort (versionTags v1) == sort (versionTags v2)

instance Ord Version where
  v1 `compare` v2 = versionBranch v1 `compare` versionBranch v2

showVersion :: Version -> String
showVersion (Version branch tags)
  = concat (intersperse "." (map show branch)) ++
     concatMap ('-':) tags

parseVersion :: ReadP Version
parseVersion = do
  branch <- sepBy1 (fmap read (munch1 isDigit)) (char '.')
  tags <- many (char '-' *> munch1 isAlphaNum)
  pure (Version branch tags)

makeVersion :: [Int] -> Version
makeVersion b = Version b []
