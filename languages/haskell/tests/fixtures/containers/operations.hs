module Main where

import qualified Data.IntMap as IL
import qualified Data.IntMap.Strict as IM
import qualified Data.IntSet as IS
import qualified Data.Map as L
import qualified Data.Map.Strict as M
import qualified Data.Set as S

-- The results are hashed as strings, one hash for each function.
hash :: String -> Int
hash = go 7
  where
    go h [] = h
    go h (c : cs) = let h' = (h * 131 + fromEnum c) `mod` 1000000007 in h' `seq` go h' cs

report :: Show b => String -> [b] -> IO ()
report op rs = putStrLn (op ++ " " ++ show (hash (concatMap (\r -> show r ++ ";") rs)))

-- `n` keys in [-m, m] from a linear congruential generator.
rand :: Int -> Int -> Int -> [Int]
rand seed n m = go seed n
  where
    go _ 0 = []
    go s k = let s' = (s * 1103515245 + 12345) `mod` 2147483648 in (s' `div` 65536) `mod` (2 * m + 1) - m : go s' (k - 1)

lists :: [[(Int, Int)]]
lists =
  [[], [(3, 1)], [(3, 1), (3, 2)], zip [1 .. 9] [1 ..], zip [9, 8 .. 1] [1 ..]]
    ++ [zip (rand s n m) (rand (s + 1) n 50) | (s, n, m) <- [(1, 6, 4), (2, 20, 15), (3, 60, 30), (4, 60, 200)]]

probes :: [Int]
probes = [-201, -4, 0, 1, 3, 5, 9, 10, 31]

maps :: [M.Map Int Int]
maps = map M.fromList lists

sets :: [S.Set Int]
sets = map (S.fromList . map fst) lists

pairs :: [(M.Map Int Int, M.Map Int Int)]
pairs = [(a, b) | a <- maps, b <- maps]

-- The entries, and whether the tree is valid.
v :: (Ord k) => M.Map k a -> (Bool, [(k, a)])
v m = (M.valid m, M.toList m)

vs :: Ord a => S.Set a -> (Bool, [a])
vs s = (S.valid s, S.toList s)

both :: (a -> c) -> (b -> d) -> (a, b) -> (c, d)
both f g (a, b) = (f a, g b)

main :: IO ()
main = do
  let mk = [(m, k) | m <- maps, k <- probes]
      sk = [(s, k) | s <- sets, k <- probes]
      ss = [(a, b) | a <- sets, b <- sets]
      keep x = if even x then Just (x * 2) else Nothing
  report "fromList" (map v maps)
  report "lookup" [((M.lookup k m, M.member k m), (M.notMember k m, M.findWithDefault 7 k m)) | (m, k) <- mk]
  report "near" [((M.lookupLT k m, M.lookupLE k m), (M.lookupGE k m, M.lookupGT k m)) | (m, k) <- mk]
  report "index" [(M.lookupIndex k m, [M.elemAt i m | i <- [0 .. M.size m - 1]]) | (m, k) <- mk]
  report "insert" [(v (M.insert k 5 m), v (M.insertWith (-) k 5 m)) | (m, k) <- mk]
  report "insertWithKey" [v (M.insertWithKey (\i a b -> i + 2 * a - b) k 5 m) | (m, k) <- mk]
  report "insertLookup" [both id v (M.insertLookupWithKey (\i a b -> i + 2 * a - b) k 5 m) | (m, k) <- mk]
  report "delete" [v (M.delete k m) | (m, k) <- mk]
  report "adjust" [(v (M.adjust (* 3) k m), v (M.adjustWithKey (-) k m)) | (m, k) <- mk]
  report "update" [(v (M.update keep k m), v (M.updateWithKey (\i x -> keep (i + x)) k m)) | (m, k) <- mk]
  report "updateLookup" [both id v (M.updateLookupWithKey (\_ x -> keep x) k m) | (m, k) <- mk]
  report "alter" [v (M.alter f k m) | (m, k) <- mk, f <- [const Nothing, const (Just 1), fmap (+ 1)]]
  report "alterF" [map v (M.alterF (\x -> [x, Nothing, Just 4]) k m) | (m, k) <- mk]
  report "union" [(v (M.union a b), v (M.unionWith (-) a b), v (a <> b)) | (a, b) <- pairs]
  report "unionWithKey" [v (M.unionWithKey (\k x y -> k + x - y) a b) | (a, b) <- pairs]
  report "unions" [v (M.unions maps), v (M.unionsWith (-) maps), v (mconcat (reverse maps))]
  report "difference" [(v (M.difference a b), v (a M.\\ b)) | (a, b) <- pairs]
  report "differenceWith" [v (M.differenceWith (\x y -> keep (x + y)) a b) | (a, b) <- pairs]
  report "intersection" [(v (M.intersection a b), v (M.intersectionWith (-) a b)) | (a, b) <- pairs]
  report "keys" [(v (M.restrictKeys m s), v (M.withoutKeys m s)) | m <- maps, s <- sets]
  report "submap" [(M.isSubmapOf a b, M.isSubmapOfBy (<=) a b, M.isSubmapOf a (M.union a b)) | (a, b) <- pairs]
  report "map" [(v (M.map (+ 1) m), v (M.mapWithKey (-) m), v (fmap show m)) | m <- maps]
  report "traverse" [(fmap v (M.traverseWithKey (\k x -> if k > 100 then Nothing else Just (k + x)) m), fmap v (traverse (\x -> [x, x + 1]) (M.take 3 m))) | m <- maps]
  report "mapKeys" [(v (M.mapKeys (`div` 3) m), v (M.mapKeysWith (-) (`div` 3) m)) | m <- maps]
  report "folds" [((M.foldr (-) 1 m, M.foldl (-) 1 m), (M.foldr' (-) 1 m, M.foldl' (-) 1 m)) | m <- maps]
  report "keyFolds" [(M.foldrWithKey (\k x r -> k - x - r) 1 m, M.foldlWithKey (\r k x -> k - x - r) 1 m) | m <- maps]
  report "keyFolds'" [(M.foldrWithKey' (\k x r -> k - x - r) 1 m, M.foldlWithKey' (\r k x -> k - x - r) 1 m) | m <- maps]
  report "foldMap" [((M.foldMapWithKey (\k x -> [k, x]) m, foldMap show m), (sum m, length m, null m)) | m <- maps]
  report "lists" [((M.toDescList m, M.elems m), (M.keys m, M.assocs m == M.toAscList m)) | m <- maps]
  report "keysSet" [(vs (M.keysSet m), v (M.fromSet (* 2) (M.keysSet m))) | m <- maps]
  report "fromListWith" [(v (M.fromListWith (-) xs), v (M.fromListWithKey (\k a b -> k + a - b) xs)) | xs <- lists]
  report "fromAscList" [M.toList (M.fromAscList xs) | xs <- lists]
  report "fromAscListWith" [(M.toList (M.fromAscListWith (-) xs), M.toList (M.fromAscListWithKey (\k a b -> k + a - b) xs)) | xs <- lists]
  report "fromDistinctAscList" [v (M.fromDistinctAscList (zip [1 .. n] [n ..])) | n <- [0 .. 40]]
  report "filter" [(v (M.filter even m), v (M.filterWithKey (<) m)) | m <- maps]
  report "partition" [(both v v (M.partition even m), both v v (M.partitionWithKey (<) m)) | m <- maps]
  report "mapMaybe" [(v (M.mapMaybe keep m), v (M.mapMaybeWithKey (\k x -> keep (k + x)) m)) | m <- maps]
  report "mapEither" [both v v (M.mapEither (\x -> if x > 0 then Left x else Right (show x)) m) | m <- maps]
  report "split" [(both v v (M.split k m), (\(a, b, c) -> (v a, b, v c)) (M.splitLookup k m)) | (m, k) <- mk]
  report "take" [(v (M.take k m), v (M.drop k m), both v v (M.splitAt k m)) | (m, k) <- mk]
  report "ends" [((M.lookupMin m, M.lookupMax m), (v (M.deleteMin m), v (M.deleteMax m))) | m <- maps]
  report "views" [((fmap (both id v) (M.minView m), fmap (both id v) (M.maxView m)), (fmap (both id v) (M.minViewWithKey m), fmap (both id v) (M.maxViewWithKey m))) | m <- maps]
  report "classes" [(a == b, compare a b, show a) | (a, b) <- pairs]
  report "lazy" [(v (L.insertWith (-) k 5 m), v (L.alter (fmap (+ 1)) k m), v (L.unionWith (-) m m)) | (m, k) <- mk]
  report "Set.query" [((S.member k s, S.notMember k s), ((S.lookupLT k s, S.lookupLE k s), (S.lookupGE k s, S.lookupGT k s))) | (s, k) <- sk]
  report "Set.update" [(vs (S.insert k s), vs (S.delete k s), both vs vs (S.split k s)) | (s, k) <- sk]
  report "Set.combine" [((vs (S.union a b), vs (S.difference a b)), (vs (S.intersection a b), vs (a <> b))) | (a, b) <- ss]
  report "Set.compare" [((S.isSubsetOf a b, S.isProperSubsetOf a b), (S.disjoint a b, compare a b)) | (a, b) <- ss]
  report "Set.map" [(vs (S.map (`div` 3) s), vs (S.filter even s), both vs vs (S.partition even s)) | s <- sets]
  report "Set.fold" [(((S.foldr (-) 1 s, S.foldl (-) 1 s), (S.foldr' (-) 1 s, S.foldl' (-) 1 s)), (sum s, elem 3 s)) | s <- sets]
  report "Set.lists" [(S.toDescList s, S.elems s, [S.elemAt i s | i <- [0 .. S.size s - 1]]) | s <- sets]
  report "Set.fromAscList" [(S.toList (S.fromAscList (map fst xs)), S.toList (S.fromDescList (map fst xs))) | xs <- lists]
  report "Set.fromDistinctAscList" [vs (S.fromDistinctAscList [1 .. n]) | n <- [0 .. 40 :: Int]]
  report "Set.ends" [((S.lookupMin s, S.lookupMax s), (vs (S.deleteMin s), vs (S.deleteMax s)), (fmap (both id vs) (S.minView s), fmap (both id vs) (S.maxView s))) | s <- sets]
  report "Set.products" [(vs (S.cartesianProduct a (S.fromList "ab")), S.size (S.unions sets)) | a <- sets]
  report "Set.powerSet" [vs (S.powerSet (S.fromList [1 .. n])) | n <- [0 .. 5 :: Int]]
  let ints = map IM.fromList (lists ++ [[(minBound, 1), (maxBound, 2), (-1, 3), (0, 4)]])
      isets = map IM.keysSet ints
      ik = [(m, k) | m <- ints, k <- minBound : maxBound : probes]
  report "IntMap.query" [((IM.lookup k m, IM.findWithDefault 7 k m), ((IM.lookupLT k m, IM.lookupLE k m), (IM.lookupGE k m, IM.lookupGT k m))) | (m, k) <- ik]
  report "IntMap.update" [((IM.insertWith (-) k 5 m, IM.delete k m, IM.adjust (* 3) k m), (IM.alter (fmap (+ 1)) k m, IM.split k m)) | (m, k) <- ik]
  report "IntMap.combine" [((IM.union a b, IM.unionWith (-) a b), (IM.difference a b, IM.intersection a b), compare a b) | a <- ints, b <- ints]
  report "IntMap.map" [((IM.map (+ 1) m, IM.mapWithKey (-) m, IM.mapMaybe keep m), (IM.filter even m, IM.partition even m)) | m <- ints]
  report "IntMap.fold" [(((sum m, length m), (IM.elems m, IM.keys m)), (IM.foldr (-) 1 m, IM.foldlWithKey' (\r k x -> k - x - r) 1 m)) | m <- ints]
  report "IntMap.fromList" [(IM.fromListWith (-) xs, IL.fromList xs, IM.fromAscList (zip [1 .. 9] (map snd xs))) | xs <- lists]
  report "IntMap.ends" [((IM.lookupMin m, IM.lookupMax m), (IM.minViewWithKey m, IM.maxView m)) | m <- ints]
  report "IntSet.query" [((IS.member k s, IS.split k s), ((IS.lookupLT k s, IS.lookupLE k s), (IS.lookupGE k s, IS.lookupGT k s))) | s <- isets, k <- minBound : probes]
  report "IntSet.combine" [((IS.union a b, IS.difference a b, IS.intersection a b), ((IS.isSubsetOf a b, IS.isProperSubsetOf a b), (IS.disjoint a b, compare a b))) | a <- isets, b <- isets]
  report "IntSet.map" [((IS.map (`div` 3) s, IS.filter even s, IS.partition even s), ((IS.toAscList s, IS.foldl (-) 1 s), (IS.minView s, IS.maxView s))) | s <- isets]
  print (deep 10000)

-- Whether the tree stays valid while keys are inserted and deleted.
deep :: Int -> (Bool, Int, Int)
deep n = (all M.valid [up, down, mixed], M.size mixed, sum mixed)
  where
    up = foldl' (\m k -> M.insert k k m) M.empty [1 .. n]
    down = foldl' (\m k -> M.insert k k m) M.empty [n, n - 1 .. 1]
    mixed = foldl' (\m k -> if k < 0 then M.delete (negate k) m else M.insert k k m) down (rand 5 n (2 * n))
