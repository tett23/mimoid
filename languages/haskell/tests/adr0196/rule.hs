{-# LANGUAGE OverloadedStrings #-}
{-# LANGUAGE ScopedTypeVariables #-}
-- The input and output of `importsOf` and `runRule` of peg-hooks (peg-hs 758ba17,
-- packages/peg-hooks/src/Peg/Hooks.hs:129-157). The generator is a stand-in.
module Main where

import Control.Exception (IOException, try)
import qualified Data.ByteString as BS
import qualified Data.Text as T
import qualified Data.Text.IO as TIO
import System.Exit (exitFailure)
import System.IO

importsOf :: FilePath -> IO [T.Text]
importsOf file = do
  src <- try (withFile file ReadMode (\h -> hSetEncoding h utf8 >> TIO.hGetContents h >>= \t -> T.length t `seq` pure t))
  pure $ case src of
    Left (_ :: IOException) -> []
    Right t -> T.lines t

runRule :: FilePath -> FilePath -> IO ()
runRule input output = do
  src <- withFile input ReadMode (\h -> hSetEncoding h utf8 >> TIO.hGetContents h)
  let failWith ds = mapM_ (TIO.hPutStrLn stderr) ds >> exitFailure
  code <- either failWith pure (generate src)
  mapM_ (TIO.hPutStrLn stderr) ["warning: \12354" :: T.Text]
  withFile output WriteMode (\h -> hSetEncoding h utf8 >> TIO.hPutStr h code)

generate :: T.Text -> Either [T.Text] T.Text
generate src
  | "%module" `T.isPrefixOf` src = Right (T.concat ["module \233 ", src])
  | otherwise = Left ["no module", "in the grammar"]

main :: IO ()
main = do
  writeFile "in.hpeg" "%module \12354\nrule\n"
  BS.writeFile "bad.hpeg" (BS.pack [0x25, 0xFF])
  writeFile "none.hpeg" "rule\n"
  mapM importsOf ["in.hpeg", "bad.hpeg", "missing.hpeg"] >>= print
  runRule "in.hpeg" "out.hs"
  BS.readFile "out.hs" >>= BS.hPut stdout
  runRule "none.hpeg" "none.hs"
