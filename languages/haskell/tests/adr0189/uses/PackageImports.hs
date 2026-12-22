{-# LANGUAGE PackageImports #-}
import "base" Data.Maybe (fromMaybe)
main = print (fromMaybe 1 Nothing)
