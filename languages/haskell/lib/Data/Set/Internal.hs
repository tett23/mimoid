-- Sets as weight-balanced trees (ADR 0049), with the balancing of Data.Map.Internal.
-- Data.Set exports the functions of this module, and Data.IntSet uses them (ADR 0199). The
-- algorithms follow containers 0.7; its license is in lib/NOTICE.
module Data.Set.Internal where

import Prelude hiding (drop, filter, foldl, foldl', foldr, map, null, splitAt, take, toList)
import qualified GHC.IsList as L
import qualified Prelude as P

infixl 9 \\

type role Set nominal
data Set a = Tip | Bin !Int !a !(Set a) !(Set a)

-- Query ---------------------------------------------------------------------------

size :: Set a -> Int
size Tip = 0
size (Bin n _ _ _) = n

null :: Set a -> Bool
null Tip = True
null _ = False

member :: Ord a => a -> Set a -> Bool
member x Tip = prim'seq x False
member x (Bin _ y l r) = case compare x y of
  LT -> member x l
  GT -> member x r
  EQ -> True

notMember :: Ord a => a -> Set a -> Bool
notMember x s = not (member x s)

lookupLT :: Ord a => a -> Set a -> Maybe a
lookupLT x0 = go x0 Nothing
  where
    go x best Tip = prim'seq x best
    go x best (Bin _ y l r)
      | x <= y = go x best l
      | otherwise = go x (Just y) r

lookupGT :: Ord a => a -> Set a -> Maybe a
lookupGT x0 = go x0 Nothing
  where
    go x best Tip = prim'seq x best
    go x best (Bin _ y l r)
      | x < y = go x (Just y) l
      | otherwise = go x best r

lookupLE :: Ord a => a -> Set a -> Maybe a
lookupLE x0 = go x0 Nothing
  where
    go x best Tip = prim'seq x best
    go x best (Bin _ y l r) = case compare x y of
      LT -> go x best l
      EQ -> Just y
      GT -> go x (Just y) r

lookupGE :: Ord a => a -> Set a -> Maybe a
lookupGE x0 = go x0 Nothing
  where
    go x best Tip = prim'seq x best
    go x best (Bin _ y l r) = case compare x y of
      LT -> go x (Just y) l
      EQ -> Just y
      GT -> go x best r

-- Construction --------------------------------------------------------------------

empty :: Set a
empty = Tip

singleton :: a -> Set a
singleton x = Bin 1 x Tip Tip

insert :: Ord a => a -> Set a -> Set a
insert x Tip = singleton x
insert x (Bin n y l r) = case compare x y of
  LT -> balance y (insert x l) r
  GT -> balance y l (insert x r)
  EQ -> Bin n x l r

delete :: Ord a => a -> Set a -> Set a
delete x Tip = prim'seq x Tip
delete x (Bin _ y l r) = case compare x y of
  LT -> balance y (delete x l) r
  GT -> balance y l (delete x r)
  EQ -> glue l r

-- Combination ---------------------------------------------------------------------

-- Left-biased: the element of the left set is kept for an element in both.
union :: Ord a => Set a -> Set a -> Set a
union t1 Tip = t1
union t1 (Bin 1 x _ _) = if member x t1 then t1 else insert x t1
union (Bin 1 x _ _) t2 = insert x t2
union Tip t2 = t2
union (Bin _ x l1 r1) t2 = case split x t2 of
  (l2, r2) -> link x (union l1 l2) (union r1 r2)

unions :: (Foldable f, Ord a) => f (Set a) -> Set a
unions ts = P.foldl' union empty ts

difference :: Ord a => Set a -> Set a -> Set a
difference Tip _ = Tip
difference t1 Tip = t1
difference t1 (Bin _ x l2 r2) = case split x t1 of
  (l1, r1) -> merge (difference l1 l2) (difference r1 r2)

(\\) :: Ord a => Set a -> Set a -> Set a
(\\) a b = difference a b

intersection :: Ord a => Set a -> Set a -> Set a
intersection Tip _ = Tip
intersection _ Tip = Tip
intersection (Bin _ x l1 r1) t2 = case splitMember x t2 of
  (l2, found, r2) ->
    let l = intersection l1 l2
        r = intersection r1 r2
    in if found then link x l r else merge l r

disjoint :: Ord a => Set a -> Set a -> Bool
disjoint Tip _ = True
disjoint _ Tip = True
disjoint (Bin 1 x _ _) t = notMember x t
disjoint (Bin _ x l r) t = case splitMember x t of
  (lt, found, gt) -> not found && disjoint l lt && disjoint r gt

isSubsetOf :: Ord a => Set a -> Set a -> Bool
isSubsetOf t1 t2 = size t1 <= size t2 && go t1 t2
  where
    go Tip _ = True
    go _ Tip = False
    go (Bin 1 x _ _) t = member x t
    go (Bin _ x l r) t = case splitMember x t of
      (lt, found, gt) ->
        found && size l <= size lt && size r <= size gt && go l lt && go r gt

isProperSubsetOf :: Ord a => Set a -> Set a -> Bool
isProperSubsetOf a b = size a < size b && isSubsetOf a b

cartesianProduct :: Set a -> Set b -> Set (a, b)
cartesianProduct as bs =
  fromDistinctAscList (P.concatMap (\a -> P.map (\b -> (a, b)) ys) (toAscList as))
  where
    ys = toAscList bs

powerSet :: Set a -> Set (Set a)
powerSet s = insertMin empty (foldr' step Tip s)
  where
    step x pxs = glue (insertMin (singleton x) (mapMonotonic (insertMin x) pxs)) pxs

-- Traversal -----------------------------------------------------------------------

map :: Ord b => (a -> b) -> Set a -> Set b
map f s = fromList (P.map f (toAscList s))

mapMonotonic :: (a -> b) -> Set a -> Set b
mapMonotonic _ Tip = Tip
mapMonotonic f (Bin n x l r) = Bin n (f x) (mapMonotonic f l) (mapMonotonic f r)

foldr :: (a -> b -> b) -> b -> Set a -> b
foldr _ z Tip = z
foldr f z (Bin _ x l r) = foldr f (f x (foldr f z r)) l

foldl :: (b -> a -> b) -> b -> Set a -> b
foldl _ z Tip = z
foldl f z (Bin _ x l r) = foldl f (f (foldl f z l) x) r

foldr' :: (a -> b -> b) -> b -> Set a -> b
foldr' _ z Tip = prim'seq z z
foldr' f z (Bin _ x l r) =
  let zr = foldr' f z r
  in prim'seq zr (let zx = f x zr in prim'seq zx (foldr' f zx l))

foldl' :: (b -> a -> b) -> b -> Set a -> b
foldl' _ z Tip = prim'seq z z
foldl' f z (Bin _ x l r) =
  let zl = foldl' f z l
  in prim'seq zl (let zx = f zl x in prim'seq zx (foldl' f zx r))

-- Conversion ----------------------------------------------------------------------

toAscList :: Set a -> [a]
toAscList = foldr (:) []

toDescList :: Set a -> [a]
toDescList = foldl (\xs x -> x : xs) []

toList :: Set a -> [a]
toList = toAscList

elems :: Set a -> [a]
elems = toAscList

fromList :: Ord a => [a] -> Set a
fromList xs = P.foldl' (\s x -> insert x s) Tip xs

fromAscList :: Eq a => [a] -> Set a
fromAscList xs = fromDistinctAscList (combineEq xs)

fromDescList :: Eq a => [a] -> Set a
fromDescList xs = P.foldl' (\s x -> insertMin x s) Tip (combineEq xs)

-- The first of equal neighbours is kept, unlike in Data.Map.
combineEq :: Eq a => [a] -> [a]
combineEq (x : y : rest)
  | x == y = combineEq (x : rest)
  | otherwise = x : combineEq (y : rest)
combineEq xs = xs

-- Trees to the left of the next element, smaller ones first, each with the element after it.
data Stack a = Nada | Push !a !(Set a) !(Stack a)

fromDistinctAscList :: [a] -> Set a
fromDistinctAscList = go Nada
  where
    go stk [] = linkStack Tip stk
    go stk (x : rest) = pushed (pushTop (singleton x) stk) rest
    pushed (t, stk) [] = linkStack t stk
    pushed (t, stk) (x : rest) = go (Push x t stk) rest

pushTop :: Set a -> Stack a -> (Set a, Stack a)
pushTop r (Push x l stk) | size r == size l = pushTop (bin x l r) stk
pushTop t stk = prim'seq t (t, stk)

linkStack :: Set a -> Stack a -> Set a
linkStack r Nada = r
linkStack r (Push x l stk) = linkStack (link x l r) stk

-- Filter --------------------------------------------------------------------------

filter :: (a -> Bool) -> Set a -> Set a
filter _ Tip = Tip
filter p (Bin _ x l r) =
  let l' = filter p l
      r' = filter p r
  in if p x then link x l' r' else merge l' r'

partition :: (a -> Bool) -> Set a -> (Set a, Set a)
partition _ Tip = (Tip, Tip)
partition p (Bin _ x l r) = case partition p l of
  (l1, l2) -> case partition p r of
    (r1, r2) ->
      if p x then pair (link x l1 r1) (merge l2 r2) else pair (merge l1 r1) (link x l2 r2)

split :: Ord a => a -> Set a -> (Set a, Set a)
split x s = case splitMember x s of (l, _, r) -> (l, r)

splitMember :: Ord a => a -> Set a -> (Set a, Bool, Set a)
splitMember x Tip = prim'seq x (Tip, False, Tip)
splitMember x (Bin _ y l r) = case compare x y of
  LT -> case splitMember x l of
    (lt, found, gt) -> let gt' = link y gt r in prim'seq gt' (lt, found, gt')
  GT -> case splitMember x r of
    (lt, found, gt) -> let lt' = link y l lt in prim'seq lt' (lt', found, gt)
  EQ -> (l, True, r)

pair :: a -> b -> (a, b)
pair a b = prim'seq a (prim'seq b (a, b))

-- Indexed -------------------------------------------------------------------------

elemAt :: Int -> Set a -> a
elemAt i Tip = prim'seq i (error "Set.elemAt: index out of range")
elemAt i (Bin _ x l r) = case compare i (size l) of
  LT -> elemAt i l
  GT -> elemAt (i - size l - 1) r
  EQ -> x

-- Minimum and maximum -------------------------------------------------------------

lookupMin :: Set a -> Maybe a
lookupMin Tip = Nothing
lookupMin (Bin _ x Tip _) = Just x
lookupMin (Bin _ _ l _) = lookupMin l

lookupMax :: Set a -> Maybe a
lookupMax Tip = Nothing
lookupMax (Bin _ x _ Tip) = Just x
lookupMax (Bin _ _ _ r) = lookupMax r

findMin :: Set a -> a
findMin s = case lookupMin s of
  Just x -> x
  Nothing -> error "Set.findMin: empty set has no minimal element"

findMax :: Set a -> a
findMax s = case lookupMax s of
  Just x -> x
  Nothing -> error "Set.findMax: empty set has no maximal element"

deleteMin :: Set a -> Set a
deleteMin s = case minView s of
  Nothing -> Tip
  Just (_, t) -> t

deleteMax :: Set a -> Set a
deleteMax s = case maxView s of
  Nothing -> Tip
  Just (_, t) -> t

minView :: Set a -> Maybe (a, Set a)
minView Tip = Nothing
minView (Bin _ x l r) = let v = minViewSure x l r in prim'seq v (Just v)

maxView :: Set a -> Maybe (a, Set a)
maxView Tip = Nothing
maxView (Bin _ x l r) = let v = maxViewSure x l r in prim'seq v (Just v)

-- Instances -----------------------------------------------------------------------

instance Eq a => Eq (Set a) where
  a == b = size a == size b && toAscList a == toAscList b

instance Ord a => Ord (Set a) where
  compare a b = compare (toAscList a) (toAscList b)

instance Show a => Show (Set a) where
  showsPrec d s = showParen (d > 10) (showString "fromList " . shows (toAscList s))

instance Ord a => Semigroup (Set a) where
  (<>) = union

instance Ord a => Monoid (Set a) where
  mempty = Tip
  mconcat = unions

instance Ord a => L.IsList (Set a) where
  type Item (Set a) = a
  fromList = fromList
  toList = toList

instance Foldable Set where
  foldMap _ Tip = mempty
  foldMap f (Bin 1 x _ _) = f x
  foldMap f (Bin _ x l r) = foldMap f l <> (f x <> foldMap f r)
  foldr f z s = foldr f z s
  foldl f z s = foldl f z s
  foldl' f z s = foldl' f z s
  toList = toAscList
  null s = size s == 0
  length = size

-- Balancing -----------------------------------------------------------------------

-- Whether the elements ascend, the tree is balanced and the sizes are right.
valid :: Ord a => Set a -> Bool
valid s = ordered (toAscList s) && balanced s && sized s
  where
    -- `&&` would not make the recursion a tail call on wasm.
    ordered (a : b : rest) = if a < b then ordered (b : rest) else False
    ordered _ = True
    balanced Tip = True
    balanced (Bin _ _ l r) =
      (size l + size r <= 1 || (size l <= 3 * size r && size r <= 3 * size l))
        && balanced l
        && balanced r
    sized Tip = True
    sized (Bin n _ l r) = n == size l + size r + 1 && sized l && sized r

glue :: Set a -> Set a -> Set a
glue Tip r = r
glue l Tip = l
glue l@(Bin sl xl ll lr) r@(Bin sr xr rl rr) =
  if sl > sr
    then case maxViewSure xl ll lr of (x, l') -> balance x l' r
    else case minViewSure xr rl rr of (x, r') -> balance x l r'

insertMin :: a -> Set a -> Set a
insertMin x Tip = singleton x
insertMin x (Bin _ y l r) = balance y (insertMin x l) r

insertMax :: a -> Set a -> Set a
insertMax x Tip = singleton x
insertMax x (Bin _ y l r) = balance y l (insertMax x r)

link :: a -> Set a -> Set a -> Set a
link x Tip r = insertMin x r
link x l Tip = insertMax x l
link x l@(Bin sl y ly ry) r@(Bin sr z lz rz)
  | 3 * sl < sr = balance z (link x l lz) rz
  | 3 * sr < sl = balance y ly (link x ry r)
  | otherwise = bin x l r

merge :: Set a -> Set a -> Set a
merge Tip r = r
merge l Tip = l
merge l@(Bin sl x lx rx) r@(Bin sr y ly ry)
  | 3 * sl < sr = balance y (merge l ly) ry
  | 3 * sr < sl = balance x lx (merge rx r)
  | otherwise = glue l r

minViewSure :: a -> Set a -> Set a -> (a, Set a)
minViewSure x Tip r = (x, r)
minViewSure x (Bin _ xl ll lr) r = case minViewSure xl ll lr of
  (m, l') -> let t = balance x l' r in prim'seq t (m, t)

maxViewSure :: a -> Set a -> Set a -> (a, Set a)
maxViewSure x l Tip = (x, l)
maxViewSure x l (Bin _ xr rl rr) = case maxViewSure xr rl rr of
  (m, r') -> let t = balance x l r' in prim'seq t (m, t)

bin :: a -> Set a -> Set a -> Set a
bin x l r = Bin (size l + size r + 1) x l r

balance :: a -> Set a -> Set a -> Set a
balance x l r
  | sl + sr <= 1 = Bin (sl + sr + 1) x l r
  | sr > 3 * sl = rotateL x l r
  | sl > 3 * sr = rotateR x l r
  | otherwise = Bin (sl + sr + 1) x l r
  where
    sl = size l
    sr = size r

rotateL :: a -> Set a -> Set a -> Set a
rotateL x l r = case r of
  Bin _ _ ly ry | size ly < 2 * size ry -> singleL x l r
  _ -> doubleL x l r

rotateR :: a -> Set a -> Set a -> Set a
rotateR x l r = case l of
  Bin _ _ ly ry | size ry < 2 * size ly -> singleR x l r
  _ -> doubleR x l r

singleL :: a -> Set a -> Set a -> Set a
singleL x1 t1 (Bin _ x2 t2 t3) = bin x2 (bin x1 t1 t2) t3
singleL x1 t1 Tip = bin x1 t1 Tip

singleR :: a -> Set a -> Set a -> Set a
singleR x1 (Bin _ x2 t1 t2) t3 = bin x2 t1 (bin x1 t2 t3)
singleR x1 Tip t3 = bin x1 Tip t3

doubleL :: a -> Set a -> Set a -> Set a
doubleL x1 t1 (Bin _ x2 (Bin _ x3 t2 t3) t4) = bin x3 (bin x1 t1 t2) (bin x2 t3 t4)
doubleL x1 t1 t2 = singleL x1 t1 t2

doubleR :: a -> Set a -> Set a -> Set a
doubleR x1 (Bin _ x2 t1 (Bin _ x3 t2 t3)) t4 = bin x3 (bin x2 t1 t2) (bin x1 t3 t4)
doubleR x1 t1 t2 = singleR x1 t1 t2
