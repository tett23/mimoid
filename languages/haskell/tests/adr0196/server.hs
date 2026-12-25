{-# LANGUAGE LambdaCase #-}
{-# LANGUAGE OverloadedStrings #-}
{-# LANGUAGE ScopedTypeVariables #-}
-- The input and output of `runServer` of peg-lsp (peg-hs 758ba17,
-- packages/peg-lsp/src/Peg/Lsp.hs:49-95). A message is a line here, and its answer is its
-- length. The diagnostics are the number of the messages that no answer has followed yet.
module Main where

import Control.Exception (IOException, try)
import qualified Data.ByteString as BS
import qualified Data.ByteString.Char8 as BC
import qualified Data.Text.IO as TIO
import System.Exit (ExitCode (..), exitWith)
import System.IO

data State = State Int

runServer :: Handle -> Handle -> IO Int
runServer input output = do
  hSetBinaryMode input True
  hSetBinaryMode output True
  hSetBuffering output (BlockBuffering Nothing)
  loop (State 0) BS.empty
  where
    loop st buf = do
      chunk <- BS.hGetSome input 65536
      if BS.null chunk
        then pure 1
        else do
          let (frames, rest) = decodeFrames (buf <> chunk)
          handleAll st frames >>= \case
            Left code -> pure code
            Right st' -> if BS.length rest > 100 then stop else continue st' rest
    stop = TIO.hPutStrLn stderr ("server: " <> "message too long \233") >> pure 1
    continue st' rest = do
      waiting <- if BS.null rest then inputWaiting else pure True
      st'' <- if waiting then pure st' else publish st'
      loop st'' rest
    handleAll st [] = pure (Right st)
    handleAll (State n) (f : fs)
      | f == "exit" = pure (Left 0)
      | otherwise = do
          send [BC.pack (show (BS.length f)), "\r\n"]
          handleAll (State (n + 1)) fs
    publish (State n) = send [BC.pack ("pending " ++ show n ++ "\r\n")] >> pure (State 0)
    send out = do
      mapM_ (BS.hPut output) out
      hFlush output
    inputWaiting = either (\(_ :: IOException) -> False) id <$> try (hWaitForInput input 0)

decodeFrames :: BS.ByteString -> ([BS.ByteString], BS.ByteString)
decodeFrames b = case BC.lines b of
  [] -> ([], BS.empty)
  ls | BS.unpack (BS.drop (BS.length b - 1) b) == [10] -> (ls, BS.empty)
     | otherwise -> (init ls, last ls)

main :: IO ()
main = do
  code <- runServer stdin stdout
  exitWith (if code == 0 then ExitSuccess else ExitFailure code)
