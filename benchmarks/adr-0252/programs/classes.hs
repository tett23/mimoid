module Main where
import Data.List (sortBy, foldl')
import Data.Ord (comparing)
-- user classes with superclasses, Functor, Foldable, Monoid, and a parser as a Monad
data Tree a = Leaf | Node (Tree a) a (Tree a)
instance Functor Tree where { fmap _ Leaf = Leaf; fmap f (Node l x r) = Node (fmap f l) (f x) (fmap f r) }
instance Foldable Tree where { foldr _ z Leaf = z; foldr f z (Node l x r) = foldr f (f x (foldr f z r)) l }
insert :: Ord a => a -> Tree a -> Tree a
insert x Leaf = Node Leaf x Leaf
insert x t@(Node l y r) = case compare x y of { LT -> Node (insert x l) y r; GT -> Node l y (insert x r); EQ -> t }
newtype P a = P { runP :: String -> Maybe (a, String) }
instance Functor P where fmap f (P g) = P (\s -> case g s of { Nothing -> Nothing; Just (a, r) -> Just (f a, r) })
instance Applicative P where { pure a = P (\s -> Just (a, s)); P f <*> P g = P (\s -> case f s of { Nothing -> Nothing; Just (h, r) -> case g r of { Nothing -> Nothing; Just (a, q) -> Just (h a, q) } }) }
instance Monad P where P g >>= k = P (\s -> case g s of { Nothing -> Nothing; Just (a, r) -> runP (k a) r })
orElse :: P a -> P a -> P a
orElse (P f) (P g) = P (\s -> case f s of { Nothing -> g s; r -> r })
sat :: (Char -> Bool) -> P Char
sat ok = P (\s -> case s of { (c : r) | ok c -> Just (c, r); _ -> Nothing })
many1 :: P a -> P [a]
many1 p = do { x <- p; xs <- many1 p `orElse` pure []; pure (x : xs) }
number :: P Int
number = foldl' (\a c -> a * 10 + fromEnum c - 48) 0 <$> many1 (sat (\c -> c >= '0' && c <= '9'))
expr :: P Int
expr = do { t <- term; rest t }
  where rest a = (do { _ <- sat (== '+'); t <- term; rest ((a + t) `mod` 1000003) }) `orElse` pure a
term :: P Int
term = do { f <- factor; rest f }
  where rest a = (do { _ <- sat (== '*'); t <- factor; rest (a * t `mod` 1000003) }) `orElse` pure a
factor :: P Int
factor = number `orElse` (do { _ <- sat (== '('); e <- expr; _ <- sat (== ')'); pure e })
main :: IO ()
main = do
  let t = foldr insert Leaf [(i * 7919) `mod` 5003 | i <- [1 .. 4000 :: Int]]
  print (sum (fmap (* 2) t), length t, maximum t)
  let ps = sortBy (comparing snd) [(i, (i * 31) `mod` 1009) | i <- [1 .. 3000 :: Int]]
  print (foldl' (\a (i, k) -> (a * 3 + i + k) `mod` 1000003) 0 ps)
  let s = concat (replicate 400 "(12+3)*4+7*(8+9*(1+2))+")
  print (fmap fst (runP expr (s ++ "1")))
