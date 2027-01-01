-- Lazy text I/O (ADRs 0198 and 0379).
module Data.Text.Lazy.IO
  ( readFile
  , putStr
  , putStrLn
  , hPutStr
  , hPutStrLn
  , writeFile
  , appendFile
  ) where

import Prelude hiding (appendFile, putStr, putStrLn, readFile, writeFile)
import qualified Data.Text.IO as T
import qualified Data.Text.Lazy as Lazy
import Data.Text.Internal.Lazy (Text, foldrChunks)
import GHC.Internal.IO (readFileLazy)
import System.IO (Handle, IOMode (..), stdout, withFile)

readFile :: FilePath -> IO Text
readFile path = fmap Lazy.pack (readFileLazy path)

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
