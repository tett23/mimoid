module Main where
import Control.Applicative
import Control.Monad
import Data.Foldable
import Data.List
import Data.Semigroup
import Data.Traversable
import Prelude

-- Each name comes from two or more of the modules above, unqualified.
main :: IO ()
main = do
  mapM_ print [1]
  forM_ [2] print
  sequence_ [print 3]
  print =<< mapM return [4]
  print =<< forM [5] return
  print =<< sequence [return 6]
  print (concat [[7], [8]])
  print (concatMap show [9, 10])
  print (and [True])
  print (or [False])
  print (any even [1])
  print (all odd [1])
  print (notElem 1 [2])
  print (elem 1 [2])
  print (foldl' (+) 0 [1, 2])
  print (foldr (-) 0 [1, 2])
  print (foldl (-) 0 [1, 2])
  print (foldr1 (-) [1, 2])
  print (foldl1 (-) [1, 2])
  print (maximum [1, 2])
  print (minimum [1, 2])
  print (sum [1, 2])
  print (product [1, 2])
  print (null [1])
  print (length [1])
  print (find even [1, 2])
  print (liftA2 (+) [1] [2])
  print (fst (mapAccumL (\a b -> (a + b, b)) 0 [1, 2]))
  print (msum [Nothing, Just 1])
  print (asum [Just 2])
  print ((1 :: Int) <$ Just 'a')
  print (stimes 2 "a")
  print ("b" <> "c")
  print (cycle [1, 2] !! 3)
  print (span even [2, 1])
  print (break even [1, 2])
  print (zipWith3 (,,) [1] [2] [3])
