{-# LANGUAGE QuasiQuotes #-}
import Language.Haskell.TH.Quote
main = print [dataToExpQ|1|]
