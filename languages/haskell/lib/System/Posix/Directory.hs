-- System.Posix.Directory (ADR 0212).
module System.Posix.Directory (createDirectory) where

import GHC.Internal.Path (createDirectoryWithMode)
import System.Posix.Types (FileMode)

createDirectory :: FilePath -> FileMode -> IO ()
createDirectory path mode = createDirectoryWithMode path (fromIntegral mode)
