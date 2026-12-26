{-# LANGUAGE OverloadedStrings #-}
-- A8: the bytes that Peg.Runtime.Cbor.Direct writes to C memory. The module is in peg-hs.
module Main where

import qualified Data.ByteString as BS
import Data.List (foldl')
import qualified Data.Set as S
import Data.Text (Text)
import qualified Data.Text as T
import Foreign.C.Types
import qualified Peg.Runtime.Cbor as Cbor
import qualified Peg.Runtime.Cbor.Direct as Direct
import Peg.Runtime.Internal (Expected (..), Pos (..), SyntaxError (..))
import Peg.Runtime.Json (Json (..), parseResultJson)
import Peg.Runtime.Syntax
  ( Child (..)
  , SyntaxKind (..)
  , SyntaxNode
  , errorKind
  , syntaxRoot
  )

foreign import ccall unsafe "abs" c_abs :: CInt -> CInt

kindName :: SyntaxKind -> Text
kindName (SyntaxKind 0) = "root"
kindName (SyntaxKind 1) = "expr"
kindName (SyntaxKind 2) = "ident"
kindName k | k == errorKind = "error"
kindName (SyntaxKind n) = T.pack ("k" ++ show n)

check :: String -> SyntaxNode -> [SyntaxError] -> Maybe Json -> IO ()
check label root errs ast = do
  let direct = Direct.renderParseResultCbor kindName root errs ast
      hash = foldl' (\h b -> (h * 31 + fromIntegral b) `mod` 1000000007) 7 (BS.unpack direct) :: Int
  putStrLn (label ++ ": " ++ show (direct == Cbor.renderCbor (parseResultJson kindName root errs ast)))
  print (BS.length direct, hash, BS.unpack (BS.take 48 direct))

main :: IO ()
main = do
  print (c_abs (-7))
  check "empty" (syntaxRoot "" (SyntaxKind 0) []) [] Nothing
  let kids =
        [ CNode (SyntaxKind 1) 0 12
            [CToken (SyntaxKind 2) 0 6 (Just "head"), CToken (SyntaxKind 2) 6 12 Nothing]
            (Just "body")
        ]
      value = JObject [("ok", JBool True), ("count", JNumber (-42)), ("items", JArray [JNull, JString "x"])]
  check "tree" (syntaxRoot "hello\n世界" (SyntaxKind 0) kids) [] (Just value)
  let err =
        SyntaxError
          { syntaxErrorRange = (0, 5)
          , syntaxErrorPos = Pos 0 1 1
          , syntaxErrorLabel = Just "expr"
          , syntaxErrorMessage = Just "unexpected token"
          , syntaxErrorExpected = S.fromList [ExpectedName "ident", ExpectedLiteral "let", ExpectedClass "[a-z]", ExpectedAny, ExpectedEnd]
          }
  check "error" (syntaxRoot "hello" errorKind [CToken (SyntaxKind 2) 0 5 Nothing]) [err] (Just value)
  -- Enough for the memory to grow several times.
  let n = 5000
      many = [CToken (SyntaxKind (1 + i `mod` 9)) i (i + 1) Nothing | i <- [0 .. n - 1]]
  check "large" (syntaxRoot (T.replicate n "a") (SyntaxKind 0) many) [] (Just (JArray (map (JNumber . fromIntegral) [1 .. n])))
