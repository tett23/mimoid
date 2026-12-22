{-# LANGUAGE DeriveAnyClass, DerivingStrategies #-}
class C a where { m :: a -> String; m _ = "d" }
data T = T deriving anyclass C
main = putStrLn (m T)
