-- Data.Version (ADR 0215), from ghc-internal 9.1003.0. parseVersion and the instance of Read follow
-- with Text.ParserCombinators.ReadP (ADR 0197).
module Data.Version
  ( Version (..)
  , showVersion
  , makeVersion
  ) where

import Data.List (intersperse, sort)
import Prelude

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

makeVersion :: [Int] -> Version
makeVersion b = Version b []
