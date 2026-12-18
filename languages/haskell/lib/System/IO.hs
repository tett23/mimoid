-- System.IO (ADR 0069, ADR 0135).
module System.IO
  ( IO
  , Handle
  , stdout
  , stderr
  , putStr
  , putStrLn
  , hPutStr
  , hPutStrLn
  , print
  ) where

import Prelude (Eq, IO, Show, String, print, putStr, putStrLn)

data Handle = Stdout | Stderr deriving (Eq, Show)

stdout :: Handle
stdout = Stdout

stderr :: Handle
stderr = Stderr

hPutStr :: Handle -> String -> IO ()
hPutStr _ s = putStr s

hPutStrLn :: Handle -> String -> IO ()
hPutStrLn _ s = putStrLn s
