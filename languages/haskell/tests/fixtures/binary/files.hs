module Main (main) where

import Control.Exception
import Data.Binary
import Data.Binary.Get (ByteOffset)
import qualified Data.ByteString as S
import qualified Data.Map as M
import System.IO.Error (isDoesNotExistError)

main :: IO ()
main = do
  let m = M.fromList [(i, show i) | i <- [1 .. 5000 :: Int]]
  encodeFile "big" m
  S.readFile "big" >>= print . S.length
  back <- decodeFile "big"
  print (back == m)
  decodeFileOrFail "big" >>= \r -> print (fmap (== m) r)
  S.writeFile "short" (S.pack [0, 0, 0])
  decodeFileOrFail "short" >>= \r -> print (r :: Either (ByteOffset, String) Int)
  S.writeFile "bad" (S.pack [7])
  decodeFileOrFail "bad" >>= \r -> print (r :: Either (ByteOffset, String) Bool)
  r <- try (decodeFile "bad" :: IO Bool)
  putStrLn (either (\(ErrorCall e) -> "error: " ++ e) show r)
  e <- try (decodeFile "none" :: IO Bool)
  print (either isDoesNotExistError (const False) e)
