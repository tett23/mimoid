module Main where

import qualified Data.Map.Strict as M
import qualified Data.Set as S

-- Equal when the first fields are equal.
data K = K Int Int

instance Eq K where
  K a _ == K b _ = a == b

instance Ord K where
  compare (K a _) (K b _) = compare a b

instance Show K where
  show (K a b) = show a ++ "." ++ show b

main :: IO ()
main = do
  let one = M.singleton (K 1 1) 'a'
      l = M.fromList [(K i 1, 'l') | i <- [1 .. 4]]
      r = M.fromList [(K i 2, 'r') | i <- [3 .. 6]]
      a = S.fromList [K i 1 | i <- [1 .. 4]]
      b = S.fromList [K i 2 | i <- [3 .. 6]]
  print (M.insert (K 1 2) 'b' one, M.insertWith max (K 1 2) 'b' one)
  print (M.adjust succ (K 1 2) one, M.alter (fmap succ) (K 1 2) one, M.update Just (K 1 2) one)
  print (M.alterF (\x -> [x]) (K 1 2) one)
  print ((M.union l r, M.union one l), (M.union l one, M.union r (M.singleton (K 3 9) 'x')))
  print (M.unionWith max l r, M.unionWith max one r, M.unionWith max r (M.singleton (K 3 9) 'x'))
  print (M.intersection l r, M.intersectionWith max l r, M.intersection r l)
  print (M.fromList [(K 1 1, 'a'), (K 1 2, 'b')], M.fromListWith max [(K 1 1, 'a'), (K 1 2, 'b')])
  print (M.fromAscList [(K 1 1, 'a'), (K 1 2, 'b')], M.mapKeys (\(K _ y) -> K 0 y) r)
  print ((S.insert (K 1 2) a, S.union a b), (S.union b a, S.intersection a b, S.intersection b a))
  print (S.union a (S.singleton (K 1 2)), S.union (S.singleton (K 1 2)) a)
  print (S.fromList [K 1 1, K 1 2], S.fromAscList [K 1 1, K 1 2], S.map (\(K x y) -> K (div x 2) (x + y)) a)
