-- Persistent sequences implemented as size-balanced binary trees (ADR 0135).
module Data.Sequence
  ( Seq
  , empty
  , singleton
  , fromList
  , null
  , length
  , lookup
  , index
  , (<|)
  , (|>)
  , (><)
  ) where

import Prelude hiding (null, length, lookup, foldr, foldl)
import qualified Prelude as P
import Data.Foldable (Foldable (..))
import Data.Traversable (Traversable (..))

infixr 5 <|
infixl 5 |>
infixr 5 ><

data Seq a
  = Empty
  | Leaf a
  | Node Int (Seq a) (Seq a)

empty :: Seq a
empty = Empty

singleton :: a -> Seq a
singleton = Leaf

null :: Seq a -> Bool
null = seqNull

seqNull :: Seq a -> Bool
seqNull Empty = True
seqNull _ = False

length :: Seq a -> Int
length = seqLength

seqLength :: Seq a -> Int
seqLength Empty = 0
seqLength (Leaf _) = 1
seqLength (Node n _ _) = n

node :: Seq a -> Seq a -> Seq a
node Empty r = r
node l Empty = l
node l r = Node (length l + length r) l r

-- Weight-balanced join (ratio 3:2) to keep depth O(log n).
balance :: Seq a -> Seq a -> Seq a
balance Empty r = r
balance l Empty = l
balance l r
  | sl + sr <= 2 = node l r
  | sr > 3 * sl = rotateL l r
  | sl > 3 * sr = rotateR l r
  | otherwise = node l r
  where
    sl = length l
    sr = length r

rotateL :: Seq a -> Seq a -> Seq a
rotateL l (Node _ rl rr)
  | length rl < 2 * length rr = node (balance l rl) rr
  | otherwise = case rl of
      Node _ rll rlr -> node (balance l rll) (balance rlr rr)
      _ -> node l (Node (length rl + length rr) rl rr)
rotateL l r = node l r

rotateR :: Seq a -> Seq a -> Seq a
rotateR (Node _ ll lr) r
  | length lr < 2 * length ll = node ll (balance lr r)
  | otherwise = case lr of
      Node _ lrl lrr -> node (balance ll lrl) (balance lrr r)
      _ -> node (Node (length ll + length lr) ll lr) r
rotateR l r = node l r

(<|) :: a -> Seq a -> Seq a
x <| s = balance (Leaf x) s

(|>) :: Seq a -> a -> Seq a
s |> x = balance s (Leaf x)

(><) :: Seq a -> Seq a -> Seq a
Empty >< r = r
l >< Empty = l
l >< r
  | length l * 3 < length r = case r of
      Node _ rl rr -> balance (l >< rl) rr
      _ -> balance l r
  | length r * 3 < length l = case l of
      Node _ ll lr -> balance ll (lr >< r)
      _ -> balance l r
  | otherwise = balance l r

fromList :: [a] -> Seq a
fromList = P.foldr (<|) Empty

index :: Seq a -> Int -> a
index s i = case lookup i s of
  Nothing -> error "Data.Sequence.index: index out of bounds"
  Just x -> x

lookup :: Int -> Seq a -> Maybe a
lookup _ Empty = Nothing
lookup i (Leaf x) = if i == 0 then Just x else Nothing
lookup i (Node n l r)
  | i < 0 || i >= n = Nothing
  | i < sl = lookup i l
  | otherwise = lookup (i - sl) r
  where
    sl = length l

instance Functor Seq where
  fmap _ Empty = Empty
  fmap f (Leaf x) = Leaf (f x)
  fmap f (Node n l r) = Node n (fmap f l) (fmap f r)

instance Foldable Seq where
  foldr _ z Empty = z
  foldr f z (Leaf x) = f x z
  foldr f z (Node _ l r) = foldr f (foldr f z r) l

  foldl _ z Empty = z
  foldl f z (Leaf x) = f z x
  foldl f z (Node _ l r) = foldl f (foldl f z l) r

  null = seqNull
  length = seqLength

instance Traversable Seq where
  traverse _ Empty = pure Empty
  traverse f (Leaf x) = Leaf <$> f x
  traverse f (Node n l r) = Node n <$> traverse f l <*> traverse f r

instance Semigroup (Seq a) where
  (<>) = (><)

instance Monoid (Seq a) where
  mempty = Empty

instance Eq a => Eq (Seq a) where
  a == b = length a == length b && toList a == toList b

instance Ord a => Ord (Seq a) where
  compare a b = compare (toList a) (toList b)

instance Show a => Show (Seq a) where
  showsPrec d s = showParen (d > 10) (showString "fromList " . shows (toList s))
