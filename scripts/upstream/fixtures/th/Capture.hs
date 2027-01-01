{-# LANGUAGE TemplateHaskell #-}
module Main where
import Language.Haskell.TH
base :: Int
base = 40
return []
main :: IO ()
main = let base = 100 in print $(do
  n <- newName "base"
  body <- infixE (Just (varE n)) (varE '(+)) (Just (varE 'Main.base))
  pure (AppE (LamE [VarP n] body) (LitE (IntegerL 2))))
