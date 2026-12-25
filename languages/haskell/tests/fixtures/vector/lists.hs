module Main where

import qualified Data.List as L
import Data.Maybe (listToMaybe)
import qualified Data.Vector as V

-- Pseudorandom lists of up to 40 small numbers.
numbers :: Int -> [Int]
numbers seed = map (\x -> x `div` 65536 `mod` 20 - 5) (take (r `div` 65536 `mod` 41) (iterate next (next r)))
  where
    next x = (x * 1103515245 + 12345) `mod` 2147483648
    r = next (seed * 7919 + 17)

-- Each function on a vector and the same function on a list, with their results as text.
checks :: Int -> Int -> [Int] -> [Int] -> [(String, String, String)]
checks k j xs ys =
  [ c "length" (V.length v) (length xs)
  , c "null" (V.null v) (null xs)
  , c "take" (V.take k v) (take k xs)
  , c "drop" (V.drop k v) (drop k xs)
  , c "splitAt" (V.splitAt k v) (splitAt k xs)
  , c "slice" (V.toList (V.slice lo n v)) (take n (drop lo xs))
  , c "index" [v V.! i | i <- is] xs
  , c "index of a slice" [s V.! i | i <- [0 .. V.length s - 1]] (drop k xs)
  , c "safe index" (map (s V.!?) [-1 .. V.length s]) (Nothing : map Just (drop k xs) ++ [Nothing])
  , c "append" (v V.++ w) (xs ++ ys)
  , c "concat" (V.concat [s, w, v]) (drop k xs ++ ys ++ xs)
  , c "cons" (V.cons k s) (k : drop k xs)
  , c "snoc" (V.snoc s k) (drop k xs ++ [k])
  , c "reverse" (V.reverse s) (reverse (drop k xs))
  , c "map" (V.map (* 3) s) (map (* 3) (drop k xs))
  , c "imap" (V.imap (,) s) (zip [0 ..] (drop k xs))
  , c "concatMap" (V.concatMap (\x -> V.replicate x x) s) (concatMap (\x -> replicate x x) (drop k xs))
  , c "zipWith" (V.zipWith (-) s w) (zipWith (-) (drop k xs) ys)
  , c "zip3" (V.zip3 v s w) (zip3 xs (drop k xs) ys)
  , c "unzip" (V.unzip (V.zip s w)) (unzip (zip (drop k xs) ys))
  , c "filter" (V.filter p s) (filter p (drop k xs))
  , c "takeWhile" (V.takeWhile p s) (takeWhile p (drop k xs))
  , c "dropWhile" (V.dropWhile p s) (dropWhile p (drop k xs))
  , c "span" (V.span p v) (span p xs)
  , c "break" (V.break p v) (break p xs)
  , c "partition" (V.partition p s) (L.partition p (drop k xs))
  , c "group" (V.group (V.map (`div` 8) v)) (L.group (map (`div` 8) xs))
  , c "elem" (V.elem k v) (elem k xs)
  , c "find" (V.find p v) (L.find p xs)
  , c "findIndex" (V.findIndex p v) (listToMaybe [i | (i, x) <- zip [0 ..] xs, p x])
  , c "findIndices" (V.findIndices p v) [i | (i, x) <- zip [0 :: Int ..] xs, p x]
  , c "elemIndex" (V.elemIndex k v) (L.elemIndex k xs)
  , c "elemIndices" (V.elemIndices k v) [i | (i, x) <- zip [0 :: Int ..] xs, x == k]
  , c "foldl" (V.foldl (\a x -> a * 3 - x) 1 s) (foldl (\a x -> a * 3 - x) 1 (drop k xs))
  , c "foldl'" (V.foldl' (\a x -> a * 3 - x) 1 s) (L.foldl' (\a x -> a * 3 - x) 1 (drop k xs))
  , c "foldr" (V.foldr (\x a -> a * 3 - x) 1 s) (foldr (\x a -> a * 3 - x) 1 (drop k xs))
  , c "foldr'" (V.foldr' (\x a -> a * 3 - x) 1 s) (foldr (\x a -> a * 3 - x) 1 (drop k xs))
  , c "sum" (V.sum s) (sum (drop k xs))
  , c "product" (V.product s) (product (drop k xs))
  , c "maximum" (V.maximum (V.cons k v)) (maximum (k : xs))
  , c "minimum" (V.minimum (V.cons k v)) (minimum (k : xs))
  , c "all" (V.all p v) (all p xs)
  , c "any" (V.any p v) (any p xs)
  , c "scanl" (V.scanl (-) k s) (scanl (-) k (drop k xs))
  , c "scanl'" (V.scanl' (-) k s) (L.scanl' (-) k (drop k xs))
  , c "scanl1" (V.scanl1 (-) s) (scanl1 (-) (drop k xs))
  , c "scanr" (V.scanr (-) k s) (scanr (-) k (drop k xs))
  , c "scanr1" (V.scanr1 (-) s) (scanr1 (-) (drop k xs))
  , c "prescanl" (V.prescanl (-) k s) (init (scanl (-) k (drop k xs)))
  , c "postscanl" (V.postscanl (-) k s) (tail (scanl (-) k (drop k xs)))
  , c "prescanr" (V.prescanr (-) k s) (tail (scanr (-) k (drop k xs)))
  , c "postscanr" (V.postscanr (-) k s) (init (scanr (-) k (drop k xs)))
  , c "update" (v V.// [(i, k) | i <- is, even i]) [if even i then k else x | (i, x) <- zip [0 ..] xs]
  , c "accum" (V.accum (-) v (zip is ys)) (zipWith (-) xs (ys ++ repeat 0))
  , c "backpermute" (V.backpermute v (V.fromList (reverse is))) (reverse xs)
  , c "generate" (V.generate k (* j)) [i * j | i <- [0 .. k - 1]]
  , c "enumFromStepN" (V.enumFromStepN k j 7) (take 7 (iterate (+ j) k))
  , c "unfoldr" (V.unfoldr (\n' -> if n' > k then Nothing else Just (n', n' + 1)) 0) [0 .. k]
  , c "eq" (v == w, v == V.fromList xs) (xs == ys, True)
  , c "compare" (compare v w, compare s v) (compare xs ys, compare (drop k xs) xs)
  , c "mapM" (V.mapM (\x -> if x > 13 then Nothing else Just (x + 1)) s) (mapM (\x -> if x > 13 then Nothing else Just (x + 1)) (drop k xs))
  ]
  where
    v = V.fromList xs
    w = V.fromList ys
    s = V.drop k v
    is = [0 .. length xs - 1]
    lo = min k (length xs)
    n = min j (length xs - lo)
    p x = x < k
    c :: (Show a, Show b) => String -> a -> b -> (String, String, String)
    c name a b = (name, show a, show b)

main :: IO ()
main = do
  print (length (checks 0 0 [] []))
  mapM_
    print
    [ (seed, name, a, b)
    | seed <- [0 .. 99]
    , (name, a, b) <- checks (seed `mod` 13) (seed `mod` 5) (numbers seed) (numbers (seed + 1000))
    , a /= b
    ]
