{-# LANGUAGE DeriveLift #-}
import Language.Haskell.TH.Syntax
data T = T deriving (Lift)
main = print 1
