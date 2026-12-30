-- System.Environment (ADR 0196).
module System.Environment
  ( getArgs
  , getProgName
  , lookupEnv
  , getEnv
  ) where

import GHC.Internal.Exception (IOErrorType (..), IOException (..), throwIO)
import GHC.Internal.IO (Prim'Bytes, decodePath, encodePath)

prim'bytesNew :: Int -> IO Prim'Bytes
prim'argInto :: Int -> Prim'Bytes -> Int -> IO Int
prim'envInto :: Prim'Bytes -> Prim'Bytes -> Int -> IO Int

-- The string that `get` writes into a buffer of the given size. It returns the number of
-- bytes that it needs, or a negative number if there is no string.
stringFrom :: (Prim'Bytes -> Int -> IO Int) -> IO (Maybe String)
stringFrom get = go 256
  where
    go size = do
      buf <- prim'bytesNew size
      n <- get buf size
      if n < 0
        then return Nothing
        else if n > size then go n else return (Just (decodePath buf n))

getArgs :: IO [String]
getArgs = go 1
  where
    go i = stringFrom (prim'argInto i) >>= \arg -> case arg of
      Nothing -> return []
      Just s -> fmap (s :) (go (i + 1))

getProgName :: IO String
getProgName = fmap (maybe "" (base "")) (stringFrom (prim'argInto 0))
  where
    base acc [] = reverse acc
    base acc (c : cs) = if c == '/' then base "" cs else base (c : acc) cs

lookupEnv :: String -> IO (Maybe String)
lookupEnv name = encodePath name >>= \n -> stringFrom (prim'envInto n)

getEnv :: String -> IO String
getEnv name = lookupEnv name >>= \value -> case value of
  Just s -> return s
  Nothing -> throwIO (IOError Nothing DoesNotExistError "getEnv" "no environment variable" Nothing (Just name))
