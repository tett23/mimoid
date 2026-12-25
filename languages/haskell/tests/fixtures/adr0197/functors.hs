module Main where
import Control.Applicative
import Control.Exception (SomeException, evaluate, try)
import Control.Monad (mplus)
import Control.Monad.Fix
import Control.Monad.ST (fixST, runST)
import Control.Monad.Zip
import Data.Functor.Classes
import Data.Functor.Compose
import Data.Functor.Const (Const (..))
import Data.Functor.Identity (Identity (..))
import Data.Functor.Product
import Data.Functor.Sum
import Data.List.NonEmpty (NonEmpty (..))
import qualified Data.List.NonEmpty as NE
import qualified Data.Monoid as M
import Data.Ord (Down (..))
import Data.Proxy (Proxy (..))
import qualified Data.Semigroup as S
import Data.Tuple (Solo (..), getSolo)
import System.IO (fixIO)

-- The least fixed point of a functor, whose instances use the lifted classes.
newtype Fix f = In (f (Fix f))

instance Eq1 f => Eq (Fix f) where
  In a == In b = liftEq (==) a b

instance Ord1 f => Ord (Fix f) where
  compare (In a) (In b) = liftCompare compare a b

instance Show1 f => Show (Fix f) where
  showsPrec d (In a) = showParen (d > 10) (showString "In " . showsPrec1 11 a)

data Tree a = Leaf | Node (Tree a) a (Tree a)

instance Show a => Show (Tree a) where
  showsPrec = showsPrec1

instance Show1 Tree where
  liftShowsPrec _ _ _ Leaf = showString "Leaf"
  liftShowsPrec sp sl d (Node l x r) = showParen (d > 10)
    (showString "Node " . go 11 l . showChar ' ' . sp 11 x . showChar ' ' . go 11 r)
    where go = liftShowsPrec sp sl

main :: IO ()
main = do
  -- Fixed points.
  print (take 5 (fix (1 :)), fmap (take 4) (mfix (\x -> Just (1 : x))), take 3 (map (take 3) (mfix (\x -> [1 : x, 2 : x]))))
  print (fmap (take 3) (mfix (\x -> Right (1 : x)) :: Either Int [Int]), take 3 (mfix (\x r -> r : x) 7), fmap (take 2) (mfix (\x -> 'a' :| [head (show (length (take 1 "z")))]) `seq` Just "ab"))
  print (NE.head (fmap (take 3) (mfix (\x -> (1 : x) :| [2 : x]))), take 3 (runIdentity (mfix (\x -> Identity (1 : x)))), take 3 (getSolo (mfix (\x -> MkSolo (1 : x)))))
  print (take 2 (M.getSum (mfix (\x -> M.Sum (1 : x)))), take 2 (S.getMin (mfix (\x -> S.Min (1 : x)))), take 2 (getDown (mfix (\x -> Down (1 : x)))), fmap (take 2) (M.getFirst (mfix (\x -> M.First (Just (1 : x))))), fmap (take 2) (M.getAlt (mfix (\x -> M.Alt (Just (1 : x))))))
  xs <- fixIO (\xs -> putStrLn "once" >> return (1 : map (* 2) (take 4 xs)))
  print xs
  ys <- mfix (\ys -> return ('a' : take 3 ys))
  putStrLn ys
  print (runST (fixST (\zs -> return (1 : take 3 zs))), length (runST (mfix (\_ -> return [undefined, 1]))))
  a <- try (fixIO (\x -> x `seq` return (x :: Int)))
  putStrLn (either (\e -> show (e :: SomeException)) show a)
  b <- try (evaluate (runST (fixST (\x -> x `seq` return (x :: Int)))))
  putStrLn (either (\e -> show (e :: SomeException)) show b)
  -- Zips.
  print (mzip [1, 2, 3] "ab", mzipWith (+) (Just 1) (Just 2), munzip [(1, 'a'), (2, 'b')], mzip (1 :| [2]) ('a' :| "b"), munzip ((1, 'a') :| []))
  print (mzip (Identity 1) (Identity 'a'), munzip (MkSolo (1, 'a')), mzipWith (+) (M.Sum 1) (M.Sum 2), mzip (M.First (Just 1)) (M.First Nothing :: M.First Int), mzip (M.Alt [1, 2]) (M.Alt "ab"), mzip Proxy (Proxy :: Proxy Int), mzip (Down 1) (Down 2))
  -- The lifted classes.
  print (eq1 (Just 1) (Just 1), liftEq (\a b -> a == length b) [1, 2] ["a", "bc"], compare1 [1, 2] [1, 3], liftCompare (\a b -> compare b a) (Just 1) (Just 2), eq2 (1, 'a') (1, 'b'), compare2 (Left 1 :: Either Int Int) (Right 0))
  putStrLn (showsPrec1 11 (Just (-1)) "" ++ showsPrec1 0 [Just 1] "" ++ showsPrec1 6 (1 :| [2]) "" ++ showsPrec2 0 (1, "a") "" ++ showsPrec2 11 (Left 1 :: Either Int Int) "")
  putStrLn (showsPrec1 0 (1, 2) "" ++ showsPrec1 0 (1, 2, 3) "" ++ showsPrec1 0 (1, 'b', 3, 4) "" ++ showsPrec1 11 (Const 1 :: Const Int Int) "" ++ showsPrec1 11 (Identity 1) "" ++ showsPrec1 11 (Down 1) "" ++ showsPrec1 11 (MkSolo 1) "" ++ showsPrec1 0 (Proxy :: Proxy Int) "")
  print (In (Just (In (Just (In Nothing)))), In [In [], In [In []]] == In [In [], In [In []]], compare (In [In []]) (In []), In (Compose [Just (In (Compose []))]))
  putStrLn (showsPrec1 11 (Node Leaf 1 (Node Leaf (-2) Leaf)) "")
  print (compare1 (Down 1) (Down 2), compare1 (Identity 1) (Identity 2), compare1 (1 :| [2]) (1 :| []), eq1 (Const 'a' :: Const Char Int) (Const 'b'))
  print (readsData (readsUnaryWith readsPrec "Just" Just) 0 "(Just 5) x" :: [(Maybe Int, String)], showsUnaryWith showsPrec "F" 11 1 "", showsBinaryWith showsPrec showsPrec "G" 0 1 (-1) "")
  -- Compositions.
  let c = Compose [Just 1, Nothing, Just 3]
  print (c, Just (Compose (Just [1])), fmap (+ 1) c, sum c, length c, null (Compose [Nothing :: Maybe Int]), maximum c, elem 3 c, foldr (:) [] c)
  print (pure 1 :: Compose [] Maybe Int, Compose [Just (+ 1), Nothing] <*> Compose [Just 1, Just 2], liftA2 (,) (Compose (Just [1, 2])) (Compose (Just "ab")), traverse (\x -> [x, x + 10]) (Compose (Just [1, 2])))
  print (c == c, compare c (Compose []), c < Compose [Just 2], Compose [Just 1] <> Compose [Nothing], Compose [Just 1] <|> empty, (minBound :: Compose Identity Identity Bool), Compose (Identity (Identity 1)) + 2)
  print (getCompose (optional (Compose [Just 1])), eq1 c c, compare1 c c)
  -- Products.
  let p = Pair [1, 2] (Just 3) :: Product [] Maybe Int
  print (p, Just (Pair (Just (-1)) [2]), fmap (+ 1) p, sum p, foldr (:) [] p, traverse (\x -> if x > 0 then Just (x * 2) else Nothing) p, p == p, compare p (Pair [1, 2] Nothing), p < Pair [1, 3] Nothing, p >= p)
  print (Pair [(+ 1)] (Just (+ 2)) <*> Pair [1, 2] (Just 1), p >>= \x -> Pair [x, x] (Just (x + 1)), Pair [1] Nothing <|> Pair [2] (Just 2), mplus p p, Pair "c" "a" <> Pair "d" "b", (mempty :: Product [] [] Int), (pure 1 :: Product [] Maybe Int))
  print (mzip p p, fmap (take 2) (mfix (\x -> Pair (Just (1 : x)) (Just (2 : x)))), eq1 p p, compare1 p p)
  -- Sums.
  let l = InL [1, 2] :: Sum [] Maybe Int
      r = InR (Just 3) :: Sum [] Maybe Int
  print (l, Just r, fmap (+ 1) l, sum r, length l, traverse Just r, l == r, compare l r, compare r l, l < l, r <= r, eq1 l l, compare1 l r, 0 <$ l)
