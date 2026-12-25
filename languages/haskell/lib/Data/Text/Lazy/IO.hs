-- Writing lazy text (ADR 0198). The chunks are written one after another.
module Data.Text.Lazy.IO
  ( putStr
  , putStrLn
  , hPutStr
  , hPutStrLn
  , writeFile
  , appendFile
  ) where

import Prelude hiding (appendFile, putStr, putStrLn, writeFile)
import qualified Data.Text.IO as T
import Data.Text.Internal.Lazy (Text, foldrChunks)
import System.IO (Handle, IOMode (..), stdout, withFile)

putStr :: Text -> IO ()
putStr = hPutStr stdout

putStrLn :: Text -> IO ()
putStrLn = hPutStrLn stdout

hPutStr :: Handle -> Text -> IO ()
hPutStr h = foldrChunks (\c rest -> T.hPutStr h c >> rest) (return ())

hPutStrLn :: Handle -> Text -> IO ()
hPutStrLn h t = hPutStr h t >> T.hPutStrLn h mempty

writeFile :: FilePath -> Text -> IO ()
writeFile path t = withFile path WriteMode (\h -> hPutStr h t)

appendFile :: FilePath -> Text -> IO ()
appendFile path t = withFile path AppendMode (\h -> hPutStr h t)
