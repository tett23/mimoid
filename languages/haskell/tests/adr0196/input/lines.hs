module Main where

import Control.Exception (IOException, try)
import qualified Data.ByteString as B
import System.IO

attempt :: Show a => String -> IO a -> IO ()
attempt name act = do
  r <- try act
  putStrLn (name ++ ": " ++ either (\e -> show (e :: IOException)) show r)

main :: IO ()
main = do
  attempt "getLine" getLine
  attempt "getChar" getChar
  attempt "getChar" getChar
  attempt "hGetSome" (B.hGetSome stdin 3)
  attempt "empty line" getLine
  attempt "readLn" (readLn :: IO Int)
  attempt "readLn" (readLn :: IO [Maybe Double])
  attempt "no parse" (readLn :: IO Int)
  attempt "two values" (readIO "1 2" :: IO Int)
  attempt "readIO" (readIO " ( 7 ) " :: IO Int)
  attempt "long" (fmap length getLine)
  text <- getContents
  attempt "lazy getLine" getLine
  attempt "lazy getChar" getChar
  attempt "lazy getContents" getContents
  attempt "lazy hGetContents'" (hGetContents' stdin)
  putChar (head text)
  putChar '\n'
  print (length text, sum (map fromEnum text))
  putStrLn (reverse (take 5 (reverse text)))
  attempt "closed" getLine
  attempt "closed" getContents
