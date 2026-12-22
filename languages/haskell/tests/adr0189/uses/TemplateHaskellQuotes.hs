{-# LANGUAGE TemplateHaskellQuotes #-}
import Language.Haskell.TH
n :: Name
n = 'map
main = putStrLn (nameBase n)
