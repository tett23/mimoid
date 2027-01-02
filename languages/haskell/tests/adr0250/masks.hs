-- The state of the mask in each part of the functions that mask. `masks.out` is what GHC 9.10.3
-- prints.
module Main where

import Control.Concurrent
import Control.Exception
import Control.Monad
import System.IO

main :: IO ()
main = do
  writeFile "masks.txt" "text"
  under "unmasked" id
  under "mask" mask_
  under "uninterruptibleMask" uninterruptibleMask_

under :: String -> (IO () -> IO ()) -> IO ()
under name inside = do
  putStrLn name
  inside (mapM_ (\(function, io) -> section function io) functions)
  getMaskingState >>= print

section :: String -> ((String -> IO ()) -> IO ()) -> IO ()
section name io = do
  seen <- newMVar []
  let note place = do
        s <- getMaskingState
        old <- takeMVar seen
        putMVar seen ((place, s) : old)
  io note
  note "after"
  _ <- try (io (\place -> note place >> when (place == "body") (throwIO (userError "stop")))) :: IO (Either IOException ())
  note "after"
  places <- takeMVar seen
  putStrLn (name ++ ":" ++ concatMap (\(place, s) -> ' ' : place ++ "=" ++ short s) (reverse places))

short :: MaskingState -> String
short s = case s of
  Unmasked -> "0"
  MaskedInterruptible -> "1"
  MaskedUninterruptible -> "2"

functions :: [(String, (String -> IO ()) -> IO ())]
functions =
  [ ("bracket", \note -> bracket (note "before") (\_ -> note "end") (\_ -> note "body"))
  , ("bracket_", \note -> bracket_ (note "before") (note "end") (note "body"))
  , ("bracketOnError", \note -> bracketOnError (note "before") (\_ -> note "end") (\_ -> note "body"))
  , ("finally", \note -> note "body" `finally` note "end")
  , ("onException", \note -> note "body" `onException` note "end")
  , ("withMVar", \note -> newMVar 'a' >>= \m -> withMVar m (\_ -> note "body"))
  , ("withMVarMasked", \note -> newMVar 'a' >>= \m -> withMVarMasked m (\_ -> note "body"))
  , ("modifyMVar_", \note -> newMVar 'a' >>= \m -> modifyMVar_ m (\x -> x <$ note "body"))
  , ("modifyMVar", \note -> newMVar 'a' >>= \m -> modifyMVar m (\x -> (x, ()) <$ note "body"))
  , ("modifyMVarMasked_", \note -> newMVar 'a' >>= \m -> modifyMVarMasked_ m (\x -> x <$ note "body"))
  , ("modifyMVarMasked", \note -> newMVar 'a' >>= \m -> modifyMVarMasked m (\x -> (x, ()) <$ note "body"))
  , ("withFile", \note -> withFile "masks.txt" ReadMode (\_ -> note "body"))
  , ("forkFinally", \note -> do
      end <- newEmptyMVar
      _ <- forkFinally (note "body") (\_ -> note "end" >> putMVar end ())
      takeMVar end)
  ]
