{-# LANGUAGE TemplateHaskell #-}
module Main where
import Language.Haskell.TH

main :: IO ()
main = let local = 42 in print $(varE (mkName "local"))
