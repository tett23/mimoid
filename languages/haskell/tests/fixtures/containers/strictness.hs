{-# LANGUAGE ScopedTypeVariables #-}
import qualified Data.Map.Strict as M
import qualified Data.Map as L
import qualified Data.IntMap.Strict as IM
import qualified Data.Set as S
import Control.Exception
u :: Int
u = error "v"
t :: String -> a -> IO ()
t n x = do { r <- try (evaluate x); putStrLn (n ++ " " ++ either (\(ErrorCall m) -> m) (const "ok") r) }
main = do
  let m = M.fromList [(1,1),(2,2),(3,3)]
      um = L.fromList [(1,u),(2,2)]
      n = [(i, i) | i <- [1..3]]
  t "distinct1" (M.fromDistinctAscList [(1,u)])
  t "distinct2" (M.fromDistinctAscList [(1,1),(2,u)])
  t "distinct3" (M.fromDistinctAscList [(1,1),(2,2),(3,u)])
  t "asc2" (M.fromAscList [(1,1),(2,u)])
  t "insert" (M.insert 9 u m)
  t "insertDup" (M.insert 1 u m)
  t "insertWith" (M.insertWith (\_ _ -> u) 1 1 m)
  t "insertWithNew" (M.insertWith (\_ _ -> 1) 9 u m)
  t "insertWithArg" (M.insertWith (\_ _ -> 1) 1 u m)
  t "adjust" (M.adjust (const u) 1 m)
  t "alter" (M.alter (const (Just u)) 1 m)
  t "update" (M.update (const (Just u)) 1 m)
  t "map" (M.map (const u) m)
  t "fmap" (fmap (const u) m)
  t "mapWithKey" (M.mapWithKey (\_ _ -> u) m)
  t "traverse" (traverse (const [u]) m)
  t "traverseWithKey" (M.traverseWithKey (\_ _ -> Just u) m)
  t "traverseWithKeyV" (maybe M.empty id (M.traverseWithKey (\_ _ -> Just u) m))
  t "traverseV" (maybe M.empty id (traverse (\_ -> Just u) m))
  t "unionWith" (M.unionWith (\_ _ -> u) m m)
  t "union" (M.union m um)
  t "unionWithL" (M.unionWith (+) (M.fromList [(5,5)]) um)
  t "unionWithL2" (M.unionWith (+) (M.fromList [(5,5),(6,6)]) um)
  t "unionWithR" (M.unionWith (+) um (M.fromList [(5,5),(6,6)]))
  t "differenceWith" (M.differenceWith (\_ _ -> Just u) m m)
  t "differenceWithL" (M.differenceWith (\_ _ -> Just 1) um (M.fromList [(7,7)]))
  t "intersectionWith" (M.intersectionWith (\_ _ -> u) m m)
  t "mapMaybe" (M.mapMaybe (const (Just u)) m)
  t "mapEither" (M.mapEither (const (Left u :: Either Int Int)) m)
  t "fromSet" (M.fromSet (const u) (S.fromList [1]))
  t "fromListWith" (M.fromListWith (\_ _ -> u) [(1,1),(1,2)])
  t "mapKeysWith" (M.mapKeysWith (\_ _ -> u) (const 1) m)
  t "updateLookup" (M.updateLookupWithKey (\_ _ -> Just u) 1 m)
  t "insertLookup" (M.insertLookupWithKey (\_ _ _ -> u) 1 1 m)
  t "alterF" (maybe M.empty id (M.alterF (\_ -> Just (Just u)) 1 m))
  t "findDefault" (M.findWithDefault u 1 m)
  t "lazyKey" (L.singleton u 1)
  t "lazyInsert" (L.insert u 1 L.empty)
  t "lazyLookup" (L.lookup u (L.empty :: L.Map Int Int))
  t "setKey" (S.singleton u)
  t "monotonic" (S.mapMonotonic (const u) (S.fromList [1]))
  t "imInsert" (IM.insert 1 u IM.empty)
  t "imFmap" (fmap (const u) (IM.fromList n))
  t "imDistinct" (IM.fromDistinctAscList [(1,1),(2,u)])
  t "imMap" (IM.map (const u) (IM.fromList n))
  t "empty!" (m M.! 9)
  t "im!" (IM.fromList n IM.! 9)
  t "findMin" (M.findMin (M.empty :: M.Map Int Int))
  t "setElemAt" (S.elemAt 5 (S.fromList [1::Int]))
