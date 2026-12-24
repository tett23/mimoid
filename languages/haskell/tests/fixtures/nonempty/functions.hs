module Main where
import Control.Exception
import Data.Foldable (toList, foldl')
import qualified Data.Foldable as F
import Data.Function (on)
import qualified Data.List.NonEmpty as N
import Data.List.NonEmpty (NonEmpty (..), (<|))
import Data.Semigroup (Semigroup (..))

-- What GHC 9.10.3 shows for each function of Data.List.NonEmpty (ADR 0200).
t :: Show a => String -> a -> IO ()
t s x = do
  r <- try (evaluate (length (show x)))
  putStrLn (s ++ ": " ++ either (\(ErrorCall m) -> m) (const (show x)) r)

one, some :: NonEmpty Int
one = 7 :| []
some = 3 :| [1, 2, 3]

inf :: NonEmpty Int
inf = 1 :| [2 ..]

both :: Show b => String -> (NonEmpty Int -> b) -> IO ()
both s f = t (s ++ "/1") (f one) >> t (s ++ "/n") (f some)

newtype S = S String deriving (Eq, Show)
instance Semigroup S where
  sconcat (S a :| as) = S (a ++ concat [b | S b <- as])

main :: IO ()
main = do
  both "map" (N.map (+ 1))
  t "map/inf" (N.take 2 (N.map (+ 1) inf))
  t "map/lazy" (case N.map id undefined of _ :| _ -> 'k')
  both "intersperse" (N.intersperse 0)
  t "intersperse/inf" (N.take 4 (N.intersperse 0 inf))
  both "scanl" (N.scanl (+) 0)
  t "scanl/inf" (N.take 3 (N.scanl (+) 0 inf))
  t "scanl/empty" (N.scanl (+) 0 ([] :: [Int]))
  both "scanr" (N.scanr (+) 0)
  t "scanr/list" (N.take 2 (N.scanr (:) [] (1 :| [2 :: Int])))
  both "scanl1" (N.scanl1 (-))
  t "scanl1/inf" (N.take 3 (N.scanl1 (+) inf))
  both "scanr1" (N.scanr1 (-))
  t "transpose" (N.transpose ((1 :| [2, 3]) :| [4 :| [5], 6 :| [7, 8, 9 :: Int]]))
  t "transpose/1" (N.transpose (one :| []))
  both "sortBy" (N.sortBy (flip compare))
  both "sortWith" (N.sortWith negate)
  both "sortOn" (N.sortOn negate)
  both "sort" N.sort
  both "length" N.length
  both "head" N.head
  t "head/lazy" (N.head (1 :| undefined :: NonEmpty Int))
  both "tail" N.tail
  t "tail/lazy" (N.tail (undefined :| [2 :: Int]))
  both "last" N.last
  both "init" N.init
  t "singleton" (N.singleton 'a')
  both "<|" (0 <|)
  t "<|/lazy" (N.head (1 <| undefined :: NonEmpty Int))
  both "cons" (N.cons 0)
  both "uncons" N.uncons
  t "uncons/lazy" (case N.uncons (undefined :: NonEmpty Int) of (_, _) -> 'k')
  t "unfoldr" (N.unfoldr (\n -> (n, if n < 3 then Just (n + 1) else Nothing)) (1 :: Int))
  t "unfoldr/inf" (N.take 3 (N.unfoldr (\n -> (n, Just (n + 1))) (1 :: Int)))
  t "unfold" (N.unfold (\n -> (n, if n < 3 then Just (n + 1) else Nothing)) (1 :: Int))
  t "unfold/inf" (N.take 3 (N.unfold (\n -> (n, Just (n + 1))) (1 :: Int)))
  both "reverse" N.reverse
  both "inits" N.inits
  t "inits/inf" (N.take 3 (N.inits inf))
  t "inits/empty" (N.inits "")
  both "inits1" N.inits1
  t "inits1/inf" (N.take 2 (N.inits1 inf))
  both "tails" N.tails
  t "tails/inf" (map (take 2) (N.take 2 (N.tails inf)))
  both "tails1" N.tails1
  t "tails1/inf" (map (N.take 2) (N.take 2 (N.tails1 inf)))
  both "append" (N.append some)
  both "appendList" (`N.appendList` [9])
  t "appendList/lazy" (N.take 2 (N.appendList inf undefined))
  both "prependList" (N.prependList [8, 9])
  both "prependList/0" (N.prependList [])
  t "iterate" (N.take 3 (N.iterate (* 2) (1 :: Int)))
  t "repeat" (N.take 3 (N.repeat 'x'))
  both "cycle" (N.take 6 . N.cycle)
  t "insert" (N.insert 2 [1, 2, 3 :: Int], N.insert 5 [1 :: Int], N.insert 0 ([] :: [Int]))
  t "insert/inf" (N.take 4 (N.insert 2 inf))
  t "some1" (N.some1 (Nothing :: Maybe Int), N.some1 ([] :: [Int]))
  both "take" (N.take 2)
  both "take/neg" (N.take (-1))
  t "take/inf" (N.take 2 inf)
  both "drop" (N.drop 2)
  both "splitAt" (N.splitAt 2)
  t "splitAt/inf" (fst (N.splitAt 2 inf))
  both "takeWhile" (N.takeWhile (> 1))
  t "takeWhile/inf" (N.takeWhile (< 3) inf)
  both "dropWhile" (N.dropWhile (> 1))
  both "span" (N.span (> 1))
  t "span/inf" (take 2 (snd (N.span (< 3) inf)))
  both "break" (N.break (< 2))
  both "filter" (N.filter odd)
  t "filter/inf" (take 2 (N.filter even inf))
  both "partition" (N.partition odd)
  t "partition/inf" (take 2 (fst (N.partition even inf)))
  both "group" N.group
  t "group/0" (N.group "")
  t "group/inf" (take 2 (N.group (cycle "aab")))
  t "group/same" (N.head (head (N.group (repeat 'z'))))
  t "groupBy" (N.groupBy (\a b -> even a == even b) [2, 4, 1, 3, 6 :: Int])
  t "groupBy/first" (N.groupBy (<=) [1, 2, 0, 3, 1 :: Int])
  t "groupWith" (N.groupWith (`div` 2) [0, 1, 2, 3, 0 :: Int])
  t "groupAllWith" (N.groupAllWith (`mod` 3) [1 .. 7 :: Int])
  both "group1" N.group1
  t "group1/inf" (N.take 2 (N.group1 (N.cycle ('a' :| "ab"))))
  both "groupBy1" (N.groupBy1 ((==) `on` even))
  both "groupWith1" (N.groupWith1 even)
  both "groupAllWith1" (N.groupAllWith1 (`mod` 2))
  t "permutations" (N.permutations [1, 2, 3 :: Int], N.permutations "")
  t "permutations/inf" (map (take 3) (N.take 3 (N.permutations [1 :: Int ..])))
  t "permutations1" (N.permutations1 (1 :| [2, 3 :: Int]))
  both "isPrefixOf" (N.isPrefixOf [3, 1])
  t "isPrefixOf/lazy" (N.isPrefixOf [] (undefined :: NonEmpty Int), N.isPrefixOf [1, 2] inf)
  both "nub" N.nub
  t "nub/inf" (N.take 2 (N.nub (N.cycle (1 :| [2 :: Int]))))
  t "nubBy" (N.nubBy (\a b -> a + b == 5) (1 :| [4, 2, 3 :: Int]), N.nubBy (<) (3 :| [1, 2, 4 :: Int]))
  both "!!" (N.!! 0)
  t "!!/n" (some N.!! 3, inf N.!! 10)
  t "!!/over" (some N.!! 4)
  t "!!/neg" (some N.!! (-1))
  both "zip" (N.zip inf)
  t "zip/lazy" (case N.zip (undefined :: NonEmpty Int) (undefined :: NonEmpty Int) of _ :| _ -> 'k')
  both "zipWith" (N.zipWith (-) inf)
  t "unzip" (N.unzip ((1 :: Int, 'a') :| [(2, 'b')]), N.unzip (Just (1 :: Int, 'a')))
  t "fromList" (N.fromList "ab")
  t "fromList/0" (N.fromList "")
  both "toList" N.toList
  t "nonEmpty" (N.nonEmpty "", N.nonEmpty "ab")
  t "xor" (N.xor (True :| [True, True]), N.xor (True :| []), N.xor (False :| [True, True]))
  -- instances
  t "eq" (some == some, some == one, one /= one)
  t "eq/lazy" ((1 :| undefined) == (2 :| [] :: NonEmpty Int))
  t "ord" (compare some one, some < one, compare (1 :| []) (1 :| [2 :: Int]))
  t "max" (max some one)
  t "show" (Just some, [one], 'a' :| "bc")
  t "show/neg" ((-1) :| [-2 :: Int])
  t "show/prec" (showsPrec 5 one "", showsPrec 6 one "", (1 :| [2]) :| [3 :| [4 :: Int]])
  t "<>" (some <> one, N.take 2 (inf <> undefined))
  t "<$" ('x' <$ some)
  t "<*>" ((+) :| [(*)] <*> 5 :| [2] <*> 10 :| [20 :: Int])
  t "*>" (some *> ('a' :| "b"), some <* ('a' :| "b"))
  t ">>=" (some >>= \x -> x :| replicate (x - 1) 0)
  t ">>=/inf" (N.take 4 (inf >>= \x -> x :| [x]))
  t "pure" (pure 1 :: NonEmpty Int)
  t "foldr" (foldr (:) [] some, foldr (\x _ -> x) 0 inf, F.foldr' (-) 0 some)
  t "foldl" (foldl (-) 0 some, foldl' (-) 0 some)
  t "foldr1" (foldr1 (-) some, foldl1 (-) some, foldr1 (-) one)
  t "fold" (F.fold ("a" :| ["b"]), foldMap show some)
  t "null" (null one, length some)
  t "elem" (elem 2 some, elem 5 inf)
  t "maximum" (maximum some, minimum some)
  t "sum" (sum some, product some)
  t "null/lazy" (null (undefined :| undefined :: NonEmpty Int))
  t "toList/inf" (take 3 (toList inf))
  t "traverse" (traverse (\x -> if x > 0 then Just (x * 2) else Nothing) some)
  t "sequence" (sequenceA ([1, 2] :| [[3 :: Int]]), mapM (\x -> [x]) one)
  -- Semigroup
  t "sconcat" (sconcat ([1] :| [[2], [3 :: Int]]), sconcat ("a" :| []))
  t "sconcat/lazy" (take 3 (sconcat ("ab" :| ["c", undefined])))
  t "sconcat/ordering" (sconcat (EQ :| [LT, undefined]))
  t "sconcat/only" (S "a" <> S "b", sconcat (S "a" :| [S "b", S "c"]))
  t "stimes" (stimes (2 :: Int) (1 :| [2 :: Int]), stimes (3 :: Int) (S "x"))
  t "stimes/0" (stimes (0 :: Int) one)
  t "sconcat/nested" (sconcat (some :| [one, some]))
