{-# LANGUAGE TypeOperators #-}
module Main where

import Data.Version
import GHC.Generics
import qualified GHC.IsList as L

main :: IO ()
main = do
  print (L.fromList [1, 2, 3] :: Version)
  print (L.toList (Version [4, 5] ["x"]))
  let v = Version [1, 2] ["a"]
  print (to (from v) == v)
  case from v of
    M1 c@(M1 (s@(M1 (K1 b)) :*: t@(M1 (K1 a)))) -> do
      print (b, a)
      putStrLn (conName c ++ " " ++ show (conIsRecord c) ++ " " ++ selName s ++ " " ++ selName t)
  putStrLn (datatypeName (from v) ++ " " ++ show (isNewtype (from v)))
