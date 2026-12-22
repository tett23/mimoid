{-# LANGUAGE ExistentialQuantification #-}
data T = forall a. Show a => T a
main = case T 'x' of T a -> print a
