{-# LANGUAGE OverloadedStrings #-}
module Main where
import Control.Exception (ErrorCall, evaluate, try)
import qualified Data.ByteString as B
import qualified Data.ByteString.Char8 as BC
import qualified Data.ByteString.Lazy as L
import qualified Data.ByteString.Lazy.Char8 as LC
import Data.Foldable (toList)
import Data.List.NonEmpty (NonEmpty (..))
import qualified Data.List.NonEmpty as N
import qualified Data.Text as T
import qualified Data.Text.Lazy as TL

-- The functions of text and bytestring that give a NonEmpty, at their types in GHC 9.10.3.

strictBytes :: [B.ByteString -> NonEmpty B.ByteString]
strictBytes = [B.initsNE, B.tailsNE, BC.initsNE, BC.tailsNE]

lazyBytes :: [L.ByteString -> NonEmpty L.ByteString]
lazyBytes = [L.initsNE, L.tailsNE, LC.initsNE, LC.tailsNE]

strictText :: [T.Text -> NonEmpty T.Text]
strictText = [T.initsNE, T.tailsNE]

lazyText :: [TL.Text -> NonEmpty TL.Text]
lazyText = [TL.initsNE, TL.tailsNE]

main :: IO ()
main = do
  print [f b | b <- ["", "a", B.drop 1 "xabc"], f <- strictBytes]
  print [f b | b <- ["", "a", L.fromChunks ["ab", "c", "de"]], f <- lazyBytes]
  print [f t | t <- ["", "a", T.drop 1 "xa\233\12354\128512"], f <- strictText]
  print [f t | t <- ["", "a", TL.fromChunks ["a\233", "\12354", "\128512b"]], f <- lazyText]
  -- The lists have the same parts.
  print (all (\t -> T.inits t == toList (T.initsNE t) && T.tails t == toList (T.tailsNE t)) ["", "a", "ab\233"])
  print (all (\b -> B.inits b == toList (B.initsNE b) && B.tails b == toList (B.tailsNE b)) ["", "a", "abc"])
  print (all (\t -> TL.inits t == toList (TL.initsNE t) && TL.tails t == toList (TL.tailsNE t)) ["", "a", TL.fromChunks ["ab", "c"]])
  print (all (\b -> L.inits b == toList (L.initsNE b) && L.tails b == toList (L.tailsNE b)) ["", "a", L.fromChunks ["ab", "c"]])
  -- The first part is there before the argument is, but for the strict byte strings.
  print (N.head (T.initsNE undefined), N.head (TL.initsNE undefined))
  print (N.head (L.initsNE undefined), head (L.inits undefined))
  wanted <- mapM (try . evaluate) [N.head (B.initsNE undefined), head (B.inits undefined)]
  print [either (\e -> const "undefined" (e :: ErrorCall)) show r | r <- wanted]
  print (head (T.inits undefined), head (TL.inits undefined))
  -- The chunks of an endless argument are made when they are needed.
  print (N.take 4 (TL.initsNE (TL.cycle "ab")), N.take 4 (L.initsNE (L.cycle "ab")))
  print (map (TL.take 2) (N.take 3 (TL.tailsNE (TL.cycle "ab"))), map (L.take 2) (N.take 3 (L.tailsNE (L.cycle "ab"))))
  -- The parts of a lazy argument keep its chunks.
  print (map TL.toChunks (toList (TL.initsNE (TL.fromChunks ["ab", "c"]))), map L.toChunks (toList (L.tailsNE (L.fromChunks ["ab", "c"]))))
