{-# OPTIONS_GHC -Wno-deprecations #-}
module Main where

import Control.Applicative (Const (..), ZipList (..))
import Control.DeepSeq
import Data.Array (listArray)
import qualified Data.ByteString as B
import Data.Functor.Identity (Identity (..))
import Data.Graph (SCC (..))
import Data.IORef
import Data.Int
import qualified Data.IntMap.Strict as IM
import qualified Data.IntSet as IS
import qualified Data.Map.Strict as M
import Data.Ord (Down (..))
import Data.Proxy (Proxy (..))
import Data.Semigroup
import qualified Data.Sequence as Seq
import qualified Data.Set as S
import qualified Data.Text as T
import Data.Word
import Foreign.Ptr (Ptr, nullPtr)
import Numeric.Natural (Natural)
import System.IO.Unsafe (unsafePerformIO)

-- A value that is only evaluated by a deep evaluation of the value around it.
data Box = Box Int

unbox :: Box -> Int
unbox (Box n) = n

-- `rnf` of the box writes its number to the log.
type Log = IORef [Int]

data Item = Item Log Int

instance NFData Item where
  rnf (Item r n) = unsafePerformIO (modifyIORef r (n :))

data Tree a = Leaf | Tree (Tree a) a (Tree a)

instance NFData a => NFData (Tree a) where
  rnf Leaf = ()
  rnf (Tree l x r) = rnf l `seq` rnf x `seq` rnf r

instance NFData1 Tree where
  liftRnf _ Leaf = ()
  liftRnf f (Tree l x r) = liftRnf f l `seq` f x `seq` liftRnf f r

check :: NFData a => String -> ((Int -> Item) -> a) -> IO ()
check name make = do
  r <- newIORef []
  () <- return $! rnf (make (Item r))
  ns <- readIORef r
  putStrLn (name ++ " " ++ show (reverse ns))

tree :: (Int -> a) -> Tree a
tree i = Tree (Tree Leaf (i 1) Leaf) (i 2) (Tree Leaf (i 3) Leaf)

-- Evaluates the units from left to right and prints how many there are.
units :: [()] -> IO ()
units us = print (go 0 us)
  where
    go :: Int -> [()] -> Int
    go n [] = n
    go n (x : xs) = x `seq` go (n + 1) xs

main :: IO ()
main = do
  check "item" (\i -> i 1)
  check "list" (\i -> map i [1 .. 5])
  check "nested" (\i -> [[i 1], [], [i 2, i 3]])
  check "maybe" (\i -> [Just (i 1), Nothing, Just (i 2)])
  check "either" (\i -> [Left (i 1), Right (i 2)] :: [Either Item Item])
  check "2" (\i -> (i 1, i 2))
  check "3" (\i -> (i 1, i 2, i 3))
  check "4" (\i -> (i 1, i 2, i 3, i 4))
  check "5" (\i -> (i 1, i 2, i 3, i 4, i 5))
  check "6" (\i -> (i 1, i 2, i 3, i 4, i 5, i 6))
  check "7" (\i -> (i 1, i 2, i 3, i 4, i 5, i 6, i 7))
  check "8" (\i -> (i 1, i 2, i 3, i 4, i 5, i 6, i 7, i 8))
  check "9" (\i -> (i 1, i 2, i 3, i 4, i 5, i 6, i 7, i 8, i 9))
  check "tree" tree
  check "wrappers" (\i -> ((Identity (i 1), Down (i 2), Dual (i 3)), (Sum (i 4), Product (i 5), First (i 6), Last (i 7))))
  check "const" (\i -> (Const (i 1) :: Const Item Int, ZipList [i 2, i 3]))
  check "array" (\i -> listArray (0 :: Int, 2) [i 1, i 2, i 3])
  check "map" (\i -> M.fromList [(k, i k) | k <- [5, 3, 8, 1, 4, 7, 9]])
  check "intmap" (\i -> foldr (\k -> IM.insert k (i k)) IM.empty [5, -3, 8, 1, -4, 7, 9])
  check "scc" (\i -> [AcyclicSCC (i 1), CyclicSCC [i 2, i 3]])
  check "seq" (\i -> Seq.fromList [i 1])
  -- What stops at the head, and what does not evaluate its argument.
  check "function" (\i -> (\x -> const x (i 1)) :: Int -> Int)
  check "proxy" (\_ -> Proxy :: Proxy Item)
  -- The liftings.
  r <- newIORef []
  let i = Item r
      note n = unsafePerformIO (modifyIORef r (n :))
  units [rnf1 (tree i), rnf1 [i 4], rnf2 (i 5, i 6)]
  units [liftRnf note [7, 8], liftRnf note (Just 9), liftRnf2 note note (Left 10 :: Either Int Int)]
  units [liftRnf note (True, 11), liftRnf2 note note (12, 13), liftRnf note (tree (+ 13))]
  readIORef r >>= print . reverse
  -- The functions.
  modifyIORef r (const [])
  putStrLn (deepseq [i 1, i 2] "deepseq")
  case force (Just (i 3)) of
    Just (Item _ n) -> print n
    Nothing -> return ()
  putStrLn ((\xs -> show (length xs)) $!! [i 4, i 5])
  xs <- (\n -> [i n, i (n + 1)]) <$!!> return 6
  readIORef r >>= print . reverse
  print (length xs, unbox (Box 1))
  -- The types whose head is their normal form.
  ref <- newIORef (error "content" :: Int)
  units [rnf ref, rnf (nullPtr :: Ptr Int), rnf (T.pack "text"), rnf (B.pack [1, 2])]
  units [rnf (S.fromList "abc"), rnf (IS.fromList [1, -2]), rnf (3 :: Natural)]
  units [rnf [(1 :: Int, 2 :: Word, 3 :: Integer)], rnf (1.5 :: Float, 2.5 :: Double), rnf ('c', True, LT, ())]
  units [rnf (1 :: Int8, 2 :: Int16, 3 :: Int32, 4 :: Int64), rnf (1 :: Word8, 2 :: Word16, 3 :: Word32, 4 :: Word64)]
  units [rnf (All True, Any False), rwhnf [error "element" :: Int]]
  print (length $!! [1 .. 100 :: Int])
