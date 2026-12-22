{-# LANGUAGE RecursiveDo #-}
main = do { rec { let {a = 1 : b}; b <- return (take 2 a) }; print b }
