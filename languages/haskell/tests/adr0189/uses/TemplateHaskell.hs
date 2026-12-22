{-# LANGUAGE TemplateHaskell #-}
import Language.Haskell.TH
main = print $(return (LitE (IntegerL 1)))
