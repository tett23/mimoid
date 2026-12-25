module Main where
import Data.Bifoldable1
import Data.Foldable1 (Foldable1 (foldMap1, foldlMap1, foldlMap1', foldrMap1, toNonEmpty))
import qualified Data.Foldable1 as F
import Data.Functor.Compose
import Data.Functor.Const (Const (..))
import Data.Functor.Identity (Identity (..))
import qualified Data.Functor.Product as P
import qualified Data.Functor.Sum as Q
import Data.List.NonEmpty (NonEmpty (..))
import qualified Data.Monoid as M
import Data.Semigroup
import Data.Tuple (Solo (..))

-- What each function of the class gives for one structure.
every :: Foldable1 t => t Int -> ([String], [Int])
every t =
  ( [ foldMap1 show t, F.foldMap1' show t, foldrMap1 show (\a b -> show a ++ '(' : b) t
    , foldlMap1 show (\b a -> b ++ ')' : show a) t, foldlMap1' show (\b a -> b ++ ')' : show a) t
    , F.foldrMap1' show (\a b -> show a ++ '(' : b) t, show (toNonEmpty t) ]
  , [ F.maximum t, F.minimum t, F.head t, F.last t, F.foldr1 (-) t, F.foldl1 (-) t ] )

main :: IO ()
main = do
  let n = 3 :| [1, 2]
  print (every (MkSolo 1))
  print (every (Identity 1))
  print (every (Min 1))
  print (every (Max 1))
  print (every (M.Alt n))
  print (every (M.Ap n))
  print (every (P.Pair n (Identity 5)))
  print (every (Q.InL n :: Q.Sum NonEmpty Identity Int))
  print (every (Q.InR (Identity 4) :: Q.Sum NonEmpty Identity Int))
  print (every (Compose (n :| [4 :| [], 6 :| [5]])))
  print (F.fold1 (M.Alt ("a" :| ["b"])), F.intercalate1 ", " (Compose (Just' ("a" :| ["b"]))))
  -- An endless structure gives its first element.
  print (F.head (Compose ((1 :| undefined) :| undefined)), F.head (P.Pair (1 :| undefined) (undefined :: Identity Int)))
  print (bifold1 ("a", "b"), bifoldMap1 show show (Arg 1 'a'), bifoldMap1 show show (Left 1 :: Either Int Char), bifoldMap1 show show (Right 'a' :: Either Int Char))
  print (bifoldMap1 show show (0, 1, 'a'), bifoldMap1 show show (0, 0, 1, 'a'), bifoldMap1 show show (0, 0, 0, 1, 'a'), bifoldMap1 show show (Const 1 :: Const Int Char))
  print (bifoldMap1 Max Max (3, 5), bifoldMap1 (:| []) (:| []) (3, 5))

newtype Just' a = Just' a

instance Foldable Just' where
  foldMap f (Just' a) = f a

instance Foldable1 Just' where
  foldMap1 f (Just' a) = f a
