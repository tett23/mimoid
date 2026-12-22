{-# LANGUAGE DeriveGeneric #-}
import GHC.Generics
data T = T deriving (Generic)
main = case from T of _ -> print 1
