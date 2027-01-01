{-# LANGUAGE TemplateHaskell #-}
module Main where
import Language.Haskell.TH (Info(VarI), reify, varE)
earlier :: Int
earlier = 42
return []
main :: IO ()
main = print $(do
  info <- reify 'earlier
  case info of
    VarI name _ _ -> varE name
    _ -> fail "expected the earlier binding")
