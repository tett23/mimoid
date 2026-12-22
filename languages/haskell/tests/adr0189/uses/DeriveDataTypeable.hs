{-# LANGUAGE DeriveDataTypeable #-}
import Data.Data
data T = T deriving (Data)
main = print (toConstr T)
