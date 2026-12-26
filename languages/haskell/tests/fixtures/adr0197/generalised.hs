module Main where
import Control.Applicative
import Control.Exception (ErrorCall (..), catch, throwIO)
import Control.Monad
import qualified Control.Monad as CM
import Data.Foldable
import qualified Data.Foldable as F
import Data.IORef
import qualified Data.List as L
import qualified Data.Map as M
import Data.Semigroup
import qualified Data.Set as S
import qualified Data.Traversable as T

data Tree a = Leaf | Node (Tree a) a (Tree a)

instance Foldable Tree where
  foldMap _ Leaf = mempty
  foldMap f (Node l x r) = foldMap f l <> f x <> foldMap f r

newtype Pair a = Pair (a, a)

instance Foldable Pair where
  foldr f z (Pair (a, b)) = f a (f b z)

-- An Applicative that is no Monad, with liftA2 only.
data Log a = Log [String] a deriving Show

instance Functor Log where
  fmap f (Log w a) = Log w (f a)

instance Applicative Log where
  pure = Log []
  liftA2 f (Log v a) (Log w b) = Log (v ++ w) (f a b)

say :: String -> Log Int
say s = Log [s] (length s)

newtype Min' = Min' Int deriving (Eq, Show)

instance Semigroup Min' where
  Min' a <> Min' b = Min' (min a b)
  stimes _ x = x

newtype Str = Str String deriving Show

instance Semigroup Str where
  Str a <> Str b = Str ("(" ++ a ++ b ++ ")")

tree :: Tree Int
tree = Node (Node Leaf 1 Leaf) 2 (Node Leaf 3 Leaf)

m :: M.Map Int String
m = M.fromList [(1, "a"), (2, "b")]

main :: IO ()
main = do
  forM_ (Just 1) print
  mapM_ print tree
  mapM_ putStrLn m
  forM_ (S.fromList [3, 1, 2]) print
  forM_ (4, 5) print
  sequence_ (Just (putStrLn "s"))
  sequence_ m' 
  CM.mapM_ print (Pair (6, 7))
  F.forM_ tree print
  print (concat (Just [1, 2]))
  print (concat m)
  print (concatMap show tree)
  print (L.concatMap show (Pair (1, 2)))
  print (and (Just False))
  print (or tb)
  print (any even tree)
  print (all even tree)
  print (notElem 2 tree)
  print (L.notElem 5 tree)
  print =<< foldM (\a x -> do { print x; return (a + x) }) 0 tree
  foldM_ (\a x -> do { print (a, x); return (a * x) }) 1 (S.fromList [2, 3])
  print (foldM (\a x -> if x > 2 then Nothing else Just (a + x)) 0 tree)
  print (msum [Nothing, Just 1, Just 2])
  print (msum (M.fromList [(1, []), (2, [3]), (3, [4])]))
  print (asum tm)
  replicateM_ 2 (putStrLn "r")
  print (replicateM_ 3 (say "x"))
  print (replicateM 2 (say "ab"))
  print (replicateM 2 "ab")
  print (replicateM (-1) "ab")
  print (filterM (\x -> Log [show x] (x > 1)) [1, 2, 3])
  print (filterM (const [True, False]) [1, 2, 3])
  print (zipWithM (\a b -> Log [a] (length b)) ["p", "q"] ["r", "stu"])
  print (zipWithM_ (\a b -> Log [a ++ b] ()) ["p", "q"] ["r", "stu"])
  print (say "a" <* say "bc")
  print (say "a" *> say "bc")
  print ((+) <$> say "a" <*> say "bc")
  print (traverse say ["x", "yy"])
  print (sequenceA [say "z"])
  print (T.for ["w"] say)
  print =<< T.forM [1, 2] (\x -> return (x + 1))
  print =<< CM.forM (Just 1) (\x -> return (x + 1))
  print =<< mapM (return . length) m
  print (mapM (\x -> [x, x * 10]) [1, 2])
  print (sequence (Just [1, 2]))
  print (liftA2 (+) (Just 1) (Just 2))
  print (liftA2 (+) [1, 2] [10, 20])
  print (liftA2 (,) (Just 1) (Nothing :: Maybe Int))
  print (liftA2 (,) (Right 1) (Left "e" :: Either String Int))
  print (Just 1 *> Just 2)
  print (Just 1 <* Just 2)
  print ([1, 2] *> "ab")
  print ([1, 2] <* "ab")
  print ((Nothing :: Maybe Int) *> Just 1)
  print =<< liftA2 (+) (return 1) (return 2)
  print (foldMap' Sum tree)
  print (foldr' (-) 0 tree)
  print (foldr1 (-) tree)
  print (foldl1 (-) tree)
  print (foldr1 (-) (Pair (1, 2)))
  print (foldl1 (-) (Pair (1, 2)))
  print (foldl' (-) 0 tree)
  print (foldr (:) [] tree)
  print (stimes 3 "ab")
  print (stimes 0 "ab")
  print (stimes 3 GT)
  print (stimes 0 LT)
  print (stimes 5 (Min' 2))
  print (stimes 1 (Str "a"))
  print (stimes 2 (Str "a"))
  print (stimes 5 (Str "a"))
  print (stimes 6 (Str "a"))
  print (stimes 7 (Str "a"))
  print (stimes 3 (Sum 2))
  print (stimes 3 (Product 2))
  print (stimes 0 (All False))
  print (stimes 2 (Any True))
  print (stimes 3 (First 1))
  print (stimes 2 (Last 1))
  print (appEndo (stimes 3 (Endo (* 2))) 1)
  print (stimes 3 (Dual "ab"))
  print (stimes 0 (Endo (+ 1)) `appEndo` 1)
  print (mconcat ["a", "b"])
  print (mconcat [Sum 1, Sum 2])
  print (mconcat [LT, GT])
  print (mconcat [All True, All False])
  print [x * y | x <- [1, 2, 3], odd x, y <- [x ..  3]]
  print (forever Nothing :: Maybe Int)
  print (forever (Left 'x') :: Either Char Int)
  r <- newIORef (0 :: Int)
  let step = do
        n <- readIORef r
        when (n == 1000) (throwIO (ErrorCall "stop"))
        writeIORef r (n + 1)
  forever step `catch` \(ErrorCall e) -> putStrLn e
  print =<< readIORef r
  print =<< (return 1 <* writeIORef r 7)
  F.for_ [1 .. 1000] (\i -> modifyIORef' r (+ i)) *> (readIORef r >>= print)
  print (take 5 (L.iterate' (* 2) 1), L.scanl' (+) 0 [1, 2, 3], take 3 (L.scanl' (+) 0 [1 ..]))
  print (length (L.scanl bad 0 [1]), length (take 2 (L.iterate (bad 0) 0)))
  forced (length (L.scanl' bad 0 [1]))
  forced (length (take 1 (L.iterate' (bad 0) 0)))
  print (L.find even tree, F.find (> 3) tree, L.find (> 6) (Pair (6, 7)), find even (Just 1))
  print (L.find (> "a") m, find (> 100000) [1 ..], find (const True) (1 : error "rest"))
  where
    bad :: Int -> Int -> Int
    bad _ _ = error "forced"
    forced n = print n `catch` \(ErrorCall e) -> putStrLn e
    m' = M.fromList [(1, putStrLn "m1"), (2, putStrLn "m2")]
    tb = Node Leaf False (Node Leaf True Leaf)
    tm = Node (Node Leaf Nothing Leaf) (Just 2) (Node Leaf (Just 3) Leaf)
