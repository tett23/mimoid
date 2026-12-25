-- System.Posix.Types (ADR 0212): the modes of files.
module System.Posix.Types
  ( CMode (..)
  , FileMode
  ) where

import GHC.Internal.Posix (CMode (..))

type FileMode = CMode
