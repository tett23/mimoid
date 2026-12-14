-- Sets (ADR 0049). These functions are builtins of the lowering for now.
module Data.Set (Set, fromList, foldl') where

data Set a

fromList :: Ord a => [a] -> Set a
foldl' :: (b -> a -> b) -> b -> Set a -> b
