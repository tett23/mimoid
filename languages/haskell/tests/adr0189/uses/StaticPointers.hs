{-# LANGUAGE StaticPointers #-}
import GHC.StaticPtr
main = print (deRefStaticPtr (static 1) :: Int)
