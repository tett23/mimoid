{-# LANGUAGE AllowAmbiguousTypes, TypeApplications, ScopedTypeVariables #-}
class N a where nm :: String
instance N Int where nm = "int"
main = putStrLn (nm @Int)
