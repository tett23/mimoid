module Main where
import Control.Exception (SomeException, evaluate, try)
import Data.Foldable (foldl', foldr', foldMap', toList)
import Data.List (cycle, group, groupBy, inits, mapAccumL, partition, permutations, subsequences, tails, transpose, zipWith3)

-- | Prints the list, or that evaluating it fails.
p :: String -> String -> IO ()
p name s = do
  r <- try (evaluate (foldr seq () s)) :: IO (Either SomeException ())
  putStrLn (name ++ ": " ++ either (const "exception") (const s) r)

u :: a
u = undefined

nat :: [Int]
nat = [1 ..]

one :: [Int]
one = [1]

part :: [Int]
part = 1 : 2 : u

main :: IO ()
main = do
  p "span inf" (show (take 2 (fst (span (> 0) nat))))
  p "span part" (show (take 2 (fst (span (> 0) part))))
  p "span first" (show (fst (span (> 1) part)))
  p "span rest" (show (take 2 (snd (span (> 5) (map (+ 5) part)))))
  p "span elem" (show (length (fst (span (const True) [u, u :: Int]))))
  p "span pred" (show (fst (span (const False) [u :: Int])))
  p "span bottom" (case span (> (0 :: Int)) u of (_, _) -> "pair")
  p "break inf" (show (take 2 (fst (break (< 0) nat))))
  p "break part" (show (take 1 (fst (break (> 5) (1 : u :: [Int])))))
  p "break rest" (show (take 1 (snd (break (> 1) part))))
  p "partition inf" (show (take 2 (fst (partition even nat))))
  p "partition inf 2" (show (take 2 (snd (partition even nat))))
  p "partition part" (show (take 1 (snd (partition even part))))
  p "partition bottom" (case partition even (u :: [Int]) of (_, _) -> "pair")
  p "partition cons" (case partition even (u : u :: [Int]) of (_, _) -> "pair")
  p "foldl' first" (show (foldl' (\_ x -> x) u one))
  p "foldl' empty" (show (foldl' (\_ x -> x) (u :: Int) []))
  p "foldl' step" (show (foldl' (\_ x -> x) 0 [u, 1 :: Int]))
  p "foldl step" (show (foldl (\_ x -> x) u [u, 1 :: Int]))
  p "foldl' Maybe" (show (foldl' (\_ x -> x) u (Just (1 :: Int))))
  p "foldr' step" (show (foldr' (\x _ -> x) 0 [1, u :: Int]))
  p "foldr' first" (show (foldr' (\x _ -> x) u one))
  p "foldr step" (show (foldr (\x _ -> x) u [1, u :: Int]))
  p "foldMap' last" (show (length (foldMap' (\x -> [x]) [u, u :: Int])))
  p "transpose inf" (show (take 3 (map head (transpose [nat, map (+ 1) nat]))))
  p "transpose rows" (show (take 3 (head (transpose (map (: []) nat)))))
  p "transpose part" (show (take 1 (map (take 1) (transpose [part, u]))))
  p "transpose uneven" (show (transpose ["abc", "", "d", "ef"]))
  p "inits inf" (show (take 3 (inits nat)))
  p "inits bottom" (show (take 1 (inits (u :: [Int]))))
  p "inits part" (show (take 3 (inits part)))
  p "tails inf" (show (map (take 2) (take 3 (tails nat))))
  p "tails part" (show (length (take 3 (tails part))))
  p "tails" (show (tails "abc"))
  p "groupBy inf" (show (take 3 (groupBy (\a b -> a `div` 2 == b `div` 2) nat)))
  p "groupBy one" (show (take 3 (head (groupBy (\_ _ -> True) nat))))
  p "groupBy order" (show (groupBy (<) [1, 2, 3, 2, 5, 1, 0 :: Int]))
  p "group part" (show (take 1 (group part)))
  p "group elem" (show (length (take 1 (group [u :: Int]))))
  p "mapAccumL inf" (show (take 3 (snd (mapAccumL (\s x -> (s + x, s)) 0 nat))))
  p "mapAccumL lazy" (show (length (snd (mapAccumL (\_ _ -> u) (0 :: Int) [1, 2 :: Int])) `seq` (0 :: Int)))
  p "zipWith3 inf" (show (take 3 (zipWith3 (\a b c -> a + b + c) nat nat nat)))
  p "zipWith3 end" (show (zipWith3 (\a b c -> a + b + c) [] (u :: [Int]) (u :: [Int]) :: [Int]))
  p "zipWith3 end 2" (show (zipWith3 (\a b c -> a + b + c) one [] (u :: [Int]) :: [Int]))
  p "cycle" (show (take 5 (cycle [1, 2 :: Int])))
  p "cycle part" (show (take 2 (cycle part)))
  p "permutations inf" (show (map (take 3) (take 3 (permutations nat))))
  p "permutations" (show (permutations [1, 2, 3 :: Int]))
  p "permutations 4" (show (permutations "abcd"))
  p "subsequences inf" (show (take 5 (subsequences nat)))
  p "subsequences" (show (subsequences "abc"))
  p "scanl inf" (show (take 4 (scanl (+) 0 nat)))
  p "scanl bottom" (show (take 1 (scanl (+) 0 (u :: [Int]))))
  p "lines inf" (show (take 3 (head (lines (cycle "ab")))))
  p "lines part" (show (take 1 (lines ("a\n" ++ u))))
  p "lines rest" (show (length (take 1 (lines ('a' : u)))))
  p "lines" (show (lines "a\n\nb\n" ++ lines "\n" ++ lines "x"))
  p "words part" (show (take 1 (words ("a b" ++ u))))
  p "any inf" (show (any (> 3) nat))
  p "all part" (show (all (> 1) part))
  p "or part" (show (or (True : u)))
  p "and part" (show (and (False : u)))
  p "concat inf" (show (take 3 (concat (repeat [1 :: Int, 2]))))
  p "concatMap part" (show (take 2 (concatMap (\x -> [x, x]) part)))
  p "notElem inf" (show (notElem 3 nat))
  p "toList" (show (take 2 (toList part)))
