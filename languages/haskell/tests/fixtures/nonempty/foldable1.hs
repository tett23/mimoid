{-# LANGUAGE RankNTypes #-}
module Main where
import Control.Exception
import Data.Foldable (toList)
import Data.Foldable1 hiding (foldl1, foldr1, head, last, maximum, minimum)
import qualified Data.Foldable1 as F
import Data.Functor.Identity (Identity (..))
import Data.List.NonEmpty (NonEmpty (..))
import Data.Ord (Down (..))
import Data.Semigroup

-- What GHC 9.10.3 shows for Data.Foldable1 (ADR 0200).
t :: Show a => String -> a -> IO ()
t s x = do
  r <- try (evaluate (length (show x)))
  putStrLn (s ++ ": " ++ either (\(ErrorCall m) -> m) (const (show x)) r)

-- Only `foldMap1`.
data T a = L a | N (T a) (T a)
instance Foldable T where
  foldMap f (L a) = f a
  foldMap f (N a b) = foldMap f a <> foldMap f b
instance Foldable1 T where
  foldMap1 f (L a) = f a
  foldMap1 f (N a b) = foldMap1 f a <> foldMap1 f b

-- Only `foldrMap1`.
data U a = U a [a]
instance Foldable U where
  foldr f z (U a as) = f a (foldr f z as)
instance Foldable1 U where
  foldrMap1 g f (U a as) = go a as
    where
      go x [] = g x
      go x (y : ys) = f x (go y ys)

every :: Foldable1 t => String -> t Int -> IO ()
every s x = do
  t (s ++ " foldMap1") (foldMap1 show x, foldMap1' show x)
  t (s ++ " toNonEmpty") (toNonEmpty x)
  t (s ++ " maximum") (F.maximum x, F.minimum x)
  t (s ++ " head") (F.head x, F.last x)
  t (s ++ " foldrMap1") (foldrMap1 show g x, foldrMap1' show g x)
  t (s ++ " foldlMap1") (foldlMap1 show h x, foldlMap1' show h x)
  t (s ++ " foldr1") (F.foldr1 (-) x, F.foldr1' (-) x)
  t (s ++ " foldl1") (F.foldl1 (-) x, F.foldl1' (-) x)
  t (s ++ " foldrM1") (foldrM1 (\a b -> if a < 9 then Just (a - b) else Nothing) x)
  t (s ++ " foldlM1") (foldlM1 (\a b -> if a < 9 then Just (a - b) else Nothing) x)
  t (s ++ " foldrMapM1") (foldrMapM1 (\a -> [a, 0]) (\a b -> [a - b]) x)
  t (s ++ " foldlMapM1") (foldlMapM1 (\a -> [a, 0]) (\a b -> [a - b]) x)
  t (s ++ " maximumBy") (F.maximumBy (\a b -> compare (a `mod` 3) (b `mod` 3)) x)
  t (s ++ " minimumBy") (F.minimumBy (\a b -> compare (a `mod` 3) (b `mod` 3)) x)
  where
    g a b = "(" ++ show a ++ b ++ ")"
    h b a = "(" ++ b ++ show a ++ ")"

-- The methods of `Foldable` for a wrapper `w`.
folds :: Foldable t => String -> (forall a. a -> t a) -> IO ()
folds s w = do
  t (s ++ " foldr") (foldr (:) [2] (w 1), foldl (-) 9 (w 5), foldMap show (w 5))
  t (s ++ " foldr1") (foldr1 (-) (w 5), foldl1 (-) (w 5))
  t (s ++ " toList") (toList (w 'a'), elem 5 (w 5), elem 4 (w 5))
  t (s ++ " lazy") (null (w undefined), length (w undefined), take 1 (foldr (:) undefined (w 1)))
  t (s ++ " sum") (sum (w (-0.0)), product (w 2.5))
  t (s ++ " maximum") (maximum (w 'a'), minimum (w 'b'))

main :: IO ()
main = do
  every "NonEmpty" (5 :| [2, 8, 1])
  every "one" (5 :| [])
  every "pair" ('a', 5)
  every "foldMap1 only" (N (N (L 5) (L 2)) (N (L 8) (L 1)))
  every "foldrMap1 only" (U 5 [2, 8, 1])
  every "Identity" (Identity 5)
  every "Down" (Down 5)
  every "Dual" (Dual 5)
  every "Sum" (Sum 5)
  every "Product" (Product 5)
  every "First" (First 5)
  every "Last" (Last 5)
  folds "Identity" Identity
  folds "Down" Down
  folds "Dual" Dual
  folds "Sum" Sum
  folds "Product" Product
  folds "First" First
  folds "Last" Last
  t "intercalate1" (intercalate1 ", " ("a" :| ["b", "c"]), intercalate1 ", " ("a" :| []))
  t "intercalate1 tree" (intercalate1 ", " (N (L "a") (L "b")))
  t "lazy foldMap1" (take 3 (foldMap1 (\x -> [x]) (1 :| [2 :: Int ..])))
  t "lazy foldrMap1" (take 3 (foldrMap1 (: []) (:) (U 1 [2 :: Int ..])))
  t "lazy head" (F.head (1 :| undefined :: NonEmpty Int), F.head (U 1 [2 :: Int ..]))
  t "lazy foldlMap1" (foldlMap1 id (\_ b -> b) (1 :| [undefined, 3 :: Int]))
  t "strict foldlMap1'" (foldlMap1' id (\_ b -> b) (1 :| [undefined, 3 :: Int]))
  t "strict foldlMap1' first" (foldlMap1' id (\_ b -> b) (undefined :| [2, 3 :: Int]))
  t "strict foldrMap1'" (foldrMap1' id (\a _ -> a) (1 :| [undefined, 3 :: Int]))
  t "strict foldrMap1' last" (foldrMap1' id (\a _ -> a) (U 1 [2, undefined :: Int]))
  t "fold1" (fold1 ("a" :| ["b"]), fold1 (N (L "a") (L "b")), fold1 (U "a" ["b"]))
  t "semigroup" (foldMap1 First (1 :| [2 :: Int]), foldMap1 Last (1 :| [2 :: Int]))
