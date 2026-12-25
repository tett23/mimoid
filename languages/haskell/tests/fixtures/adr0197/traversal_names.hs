module Main where
import Data.Foldable
import Data.Function
import Data.Traversable

data Tree a = Leaf | Node (Tree a) a (Tree a) deriving Show

-- The defaults make the other two classes from `traverse`.
instance Functor Tree where fmap = fmapDefault
instance Foldable Tree where foldMap = foldMapDefault
instance Traversable Tree where
  traverse _ Leaf = pure Leaf
  traverse f (Node l x r) = Node <$> traverse f l <*> f x <*> traverse f r

tree :: Tree Int
tree = Node (Node Leaf 1 Leaf) 2 (Node Leaf 3 Leaf)

main :: IO ()
main = do
  print (foldrM (\x acc -> if x > 0 then Just (x - acc) else Nothing) 0 [5, 3, 1 :: Int])
  print (foldlM (\acc x -> if x > 0 then Just (acc - x) else Nothing) 0 [5, 3, 1 :: Int])
  _ <- foldrM (\x acc -> print x >> return (acc + x)) 0 [1, 2, 3 :: Int]
  _ <- foldlM (\acc x -> print x >> return (acc + x)) 0 [1, 2, 3 :: Int]
  print (foldlM (\_ x -> if x > 2 then Left x else Right x) 0 [1 :: Int ..])
  print (maximumBy (compare `on` negate) tree, minimumBy (compare `on` negate) tree)
  print (fmap (+ 1) tree)
  print (sum tree, toList tree, foldMap show tree)
  print (mapAccumL (\s x -> (s + x, s)) 0 tree)
  print (mapAccumR (\s x -> (s + x, s)) 0 tree)
  r <- mapAccumM (\s x -> print (s, x) >> return (s + x, s * x)) 0 tree
  print r
  print (mapAccumM (\s x -> if x < 3 then Just (s + x, s) else Nothing) 0 tree)
  print (forAccumM 1 [2, 3 :: Int] (\s x -> [(s * x, s), (s, x)]))
  print (applyWhen True (+ 1) (1 :: Int), applyWhen False undefined (1 :: Int))
  print ([1, 2, 3 :: Int] & applyWhen (1 < (2 :: Int)) reverse & map negate)
