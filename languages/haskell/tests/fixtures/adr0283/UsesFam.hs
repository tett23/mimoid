{-# LANGUAGE DataKinds, TypeApplications #-}
module Main (main) where

import Fam

main :: IO ()
main = do
  print (toKeys (insertAll [1, 2] (empty :: Bag)), firstKey (Bag [5]))
  print (insertAll "ab" "c", headOr 'z' "", headOr 'z' "y")
  putStrLn (shout "abc" ++ shout (Just 'd'))
  putStrLn (both @[Int] @Bool ++ " " ++ both @Bool @[Int])
  putStrLn (tagged @Int 'c' ++ " " ++ tagged @Bool 'c' ++ " " ++ tagged @[Int] 'c')
  putStrLn (pair @Int @Double "4")
  putStrLn (label ++ field (Proxy @"y") True)
