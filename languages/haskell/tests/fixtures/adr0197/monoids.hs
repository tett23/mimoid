module Main where
import Control.Applicative
import Control.Monad (mplus, mzero)
import Data.Bifoldable
import Data.Bifunctor
import Data.Bitraversable
import Data.Functor.Const (Const (..))
import Data.Functor.Identity (Identity (..))
import qualified Data.Monoid as M
import Data.Semigroup
import qualified Data.List.NonEmpty as NE
import Data.List.NonEmpty (NonEmpty (..))

main :: IO ()
main = do
  print (M.First (Just 1) <> M.First Nothing <> M.First (Just 3), M.Last (Just 1) <> M.Last Nothing <> M.Last (Just 3))
  print (M.getFirst (foldMap (M.First . Just) [1, 2, 3]), M.getLast (foldMap (M.Last . Just) [1, 2, 3]), (mempty :: M.First Int))
  print (sconcat (M.First Nothing :| [M.First (Just 2), undefined]), stimes 0 (M.First (Just 1)), stimes 5 (M.Last (Just 1)))
  print (fmap (+ 1) (M.First (Just 1)), M.First (Just (+ 1)) <*> M.First (Just 2), M.Last (Just 1) >>= \x -> M.Last (if x > 1 then Just x else Nothing), sum (M.Last (Just 4)))
  print (First 1 <> First 2, Last 1 <> Last 2, Min 1 <> Min 2, Max 1 <> Max 2, sconcat (Max 3 :| [Max 1, Max 9]))
  print ((mempty :: Min Int), (mempty :: Max Int), mconcat [Min 'c', Min 'a'], [Min 1 .. Min 3], (minBound :: Max Bool))
  print (Min 1 + Min 2, Max 3 * 2, negate (Min 1), fmap show (Min 1), Max (+ 1) <*> Max 1, Min 1 >>= Min . show, traverse Just (First 1))
  print (stimes 3 (Min 1), stimesMonoid 3 "ab", mtimesDefault 3 "ab", mtimesDefault 0 "ab", stimesMonoid 0 "ab", stimesMonoid 7 "a")
  print (WrapMonoid "a" <> WrapMonoid "b", (mempty :: WrappedMonoid String), mconcat [WrapMonoid [1], WrapMonoid [2]], succ (WrapMonoid 'a'))
  print (take 5 (cycle1 [1, 2]), appEndo (diff [1] <> diff [2]) [3], appEndo (stimes 3 (Endo (* 2))) 1)
  print (Arg 1 'a', Arg 1 'a' == Arg 1 'b', compare (Arg 1 'a') (Arg 2 'b'), Min (Arg 2 'a') <> Min (Arg 1 'b'), maximum [Arg 1 'a', Arg 3 'b', Arg 3 'c'])
  print (minimum [Arg 1 'a', Arg 1 'b'], fmap succ (Arg 1 'a'), bimap (+ 1) succ (Arg 1 'a'), bifoldMap show show (Arg 1 'a'), sum (Arg 'x' 3))
  print (Sum 1 + 2, Product 2 * 3, fmap (+ 1) (Sum 1), Sum (+ 1) <*> Sum 1, Product 2 >>= Product . show, (maxBound :: Sum Bool), (minBound :: All), (maxBound :: Any))
  print (Dual "a" <> Dual "b", fmap length (Dual "abc"), traverse Just (Dual 1), sequenceA [Sum 1, Sum 2], mconcat [Product 2, Product 5])
  print (M.Alt [1] <> M.Alt [2], M.Alt Nothing <> M.Alt (Just 1) <> M.Alt (Just 2), M.getAlt (foldMap M.Alt [Nothing, Just 3]), (mempty :: M.Alt [] Int), Just (M.Alt (Just (-1))))
  print (stimes 3 (M.Alt "ab"), stimes 0 (M.Alt "ab"), fmap (+ 1) (M.Alt [1]), M.Alt [(+ 1), (* 2)] <*> M.Alt [10, 20], M.Alt [1, 2] >>= \x -> M.Alt [x, x])
  print (M.Alt [1] <|> empty, mplus (M.Alt [1]) mzero, length (M.Alt [1, 2]), traverse Just (M.Alt [1, 2]), M.Alt (Just 1) < M.Alt (Just 2), M.Alt (Identity 1) + 2)
  print (M.Ap (Just "a") <> M.Ap (Just "b"), M.Ap (Just "a") <> M.Ap Nothing, (mempty :: M.Ap Maybe String), M.Ap [1, 2] + M.Ap [10, 20], (minBound :: M.Ap Maybe Bool))
  print (M.Ap [1, 2] * 3, negate (M.Ap [1]), M.Ap [1, 2] - 1, M.Ap [1] <|> M.Ap [2], M.getAp (foldMap (M.Ap . Just . show) [1, 2]), (fail "x" :: M.Ap Maybe Int))
  -- Two arguments.
  print (bifold ("a", "b"), bifoldr (:) (:) [] ('a', 'b'), bifoldl (flip (:)) (flip (:)) [] ('a', 'b'), bifoldMap show show (1, 2, 3, 'd', 5), biList (Left 1 :: Either Int Int))
  print (bisum (1, 2), biproduct (3, 4), bimaximum (3, 4), biminimum (3, 4), bilength (1, 'a'), binull (1, 2), bielem 2 (1, 2), binotElem 2 (1, 2))
  print (biand (True, False), bior (True, False), biany even odd (1, 1), biall even odd (1, 1), bifind even (1, 2), biconcat ([1], [2]), biconcatMap show show (1, 'b'))
  print (bifoldr' (+) (+) 0 (1, 2), bifoldl' (-) (-) 0 (1, 2), bifoldr1 (-) (1, 2), bifoldl1 (-) (1, 2), bimaximumBy (\_ _ -> EQ) ('a', 'b'), biminimumBy (\_ _ -> EQ) ('a', 'b'))
  print (biasum (Nothing, Just 2), bimsum ([1], [2]), bifoldrM (\a b -> [a + b]) (\a b -> [a * b, b]) 1 (2, 3), bifoldlM (\a b -> Just (a - b)) (\a b -> Just (a * b)) 1 (2, 3))
  bitraverse_ print putStrLn (1, "x")
  bifor_ (2, 'y') print print
  bisequence_ (putStrLn "a", putStrLn "b")
  print (bifoldMap show show (Const 1 :: Const Int Char), first (+ 1) (Const 1 :: Const Int Char), bitraverse Just Just (Const 1 :: Const Int Char))
  print (bitraverse Just (\x -> [x] `seq` Just (x + 1)) (1, 2), bisequenceA (Just 1, Just 'a'), bisequence (Left [1, 2] :: Either [Int] [Char]), bifor (1, 2) Just (const (Nothing :: Maybe Int)))
  print (bimapAccumL (\a b -> (a + 1, (a, b))) (\a b -> (a * 2, (a, b))) 5 ('x', 'y'), bimapAccumR (\a b -> (a + 1, (a, b))) (\a b -> (a * 2, (a, b))) 5 ('x', 'y'))
  print (bimapDefault (+ 1) not (1, True), bifoldMapDefault show show (1, True), bitraverse Just Just ('a', 'b', 1, 2), bitraverse Just Just (Arg 1 2))
  print (fst (bimapAccumL (\a _ -> (a, 'l')) (\a _ -> (a, 'r')) 'z' (undefined, undefined)))
