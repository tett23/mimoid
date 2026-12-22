{-# LANGUAGE GADTSyntax #-}
data M a where { N :: M a; J :: a -> M a }
main = case J 1 of { J n -> print n; N -> print 0 }
