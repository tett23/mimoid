{-# LANGUAGE OverloadedStrings #-}
module Main where

import Control.Exception (IOException, try)
import qualified Data.ByteString as B
import qualified Data.ByteString.Builder as BB
import qualified Data.ByteString.Char8 as C
import qualified Data.ByteString.Lazy as L
import qualified Data.ByteString.Lazy.Char8 as LC
import qualified Data.Text as T
import qualified Data.Text.IO as TIO
import qualified Data.Text.Lazy as TL
import qualified Data.Text.Lazy.IO as TLIO
import System.IO
import System.IO.Error (isDoesNotExistError)

file :: FilePath
file = "adr0198-handles.tmp"

main :: IO ()
main = do
  -- Strict bytes, whole and parts of others.
  B.putStr (B.drop 2 "xxstrict\n")
  B.hPutStr stdout "hPutStr\n"
  C.putStrLn "short"
  C.hPutStrLn stdout (C.replicate 3 'y')
  C.putStr (B.take 0 "none")
  C.writeFile file "one\n"
  C.appendFile file "two\n"
  B.appendFile file (B.drop 1 "\255\0")
  B.readFile file >>= print
  C.hPutStrLn stdout (C.replicate 1024 'z')
  -- Lazy bytes. A file is read by chunks.
  L.putStr (L.fromChunks ["la", "zy", "\n"])
  L.hPutStr stdout "lazy hPutStr\n"
  LC.putStrLn "lazy line"
  LC.hPutStrLn stdout (L.fromChunks ["a", "b"])
  L.writeFile file (L.replicate 70000 97)
  L.appendFile file "end"
  big <- L.readFile file
  print (map B.length (L.toChunks big), L.drop 69998 big)
  LC.writeFile file "p\nq"
  LC.readFile file >>= print . LC.lines
  h <- openBinaryFile file ReadMode
  rest <- L.hGetContents h
  print (L.length rest)
  hClose h
  L.writeFile file ""
  L.readFile file >>= print . L.toChunks
  missing <- try (L.readFile "adr0198-missing.tmp") :: IO (Either IOException L.ByteString)
  print (either isDoesNotExistError (const False) missing)
  BB.writeFile file (BB.intDec 12 <> BB.char7 '!')
  B.readFile file >>= print
  -- Text.
  TLIO.writeFile file (TL.fromChunks ["\228", "x\n"])
  TLIO.appendFile file "next\nlast"
  t <- openFile file ReadMode
  hSetEncoding t utf8
  TIO.hGetLine t >>= print
  TIO.hGetLine t >>= print
  TIO.hGetLine t >>= print
  end <- try (TIO.hGetLine t) :: IO (Either IOException T.Text)
  print end
  hClose t
  B.writeFile file ""
  -- The standard input.
  TIO.getLine >>= print
  L.interact (LC.map succ)
