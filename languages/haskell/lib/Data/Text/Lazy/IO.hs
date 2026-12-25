-- Writing lazy text (ADR 0198). The chunks are written one after another.
module Data.Text.Lazy.IO
  ( putStr
  , putStrLn
  , hPutStr
  , hPutStrLn
  ) where

import Prelude hiding (putStr, putStrLn)
import qualified Data.Text.IO as T
import Data.Text.Internal.Lazy (Text, foldrChunks)
import System.IO (Handle, stdout)

putStr :: Text -> IO ()
putStr = hPutStr stdout

putStrLn :: Text -> IO ()
putStrLn = hPutStrLn stdout

hPutStr :: Handle -> Text -> IO ()
hPutStr h = foldrChunks (\c rest -> T.hPutStr h c >> rest) (return ())

hPutStrLn :: Handle -> Text -> IO ()
hPutStrLn h t = hPutStr h t >> T.hPutStrLn h mempty
