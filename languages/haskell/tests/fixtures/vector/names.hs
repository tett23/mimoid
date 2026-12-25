module Main where

import qualified Data.Vector as V

-- The public names of Data.Vector with their types in vector 0.13.2.0.
n1 :: V.Vector a -> Int
n1 = V.length

n2 :: V.Vector a -> Bool
n2 = V.null

n3 :: V.Vector a -> Int -> a
n3 = (V.!)

n4 :: V.Vector a -> Int -> Maybe a
n4 = (V.!?)

n5 :: V.Vector a -> a
n5 = V.head

n6 :: V.Vector a -> a
n6 = V.last

n7 :: V.Vector a -> Int -> a
n7 = V.unsafeIndex

n8 :: V.Vector a -> a
n8 = V.unsafeHead

n9 :: V.Vector a -> a
n9 = V.unsafeLast

n10 :: Monad m => V.Vector a -> Int -> m a
n10 = V.indexM

n11 :: Monad m => V.Vector a -> m a
n11 = V.headM

n12 :: Monad m => V.Vector a -> m a
n12 = V.lastM

n13 :: Monad m => V.Vector a -> Int -> m a
n13 = V.unsafeIndexM

n14 :: Monad m => V.Vector a -> m a
n14 = V.unsafeHeadM

n15 :: Monad m => V.Vector a -> m a
n15 = V.unsafeLastM

n16 :: Int -> Int -> V.Vector a -> V.Vector a
n16 = V.slice

n17 :: V.Vector a -> V.Vector a
n17 = V.init

n18 :: V.Vector a -> V.Vector a
n18 = V.tail

n19 :: Int -> V.Vector a -> V.Vector a
n19 = V.take

n20 :: Int -> V.Vector a -> V.Vector a
n20 = V.drop

n21 :: Int -> V.Vector a -> (V.Vector a, V.Vector a)
n21 = V.splitAt

n22 :: V.Vector a -> Maybe (a, V.Vector a)
n22 = V.uncons

n23 :: V.Vector a -> Maybe (V.Vector a, a)
n23 = V.unsnoc

n24 :: Int -> Int -> V.Vector a -> V.Vector a
n24 = V.unsafeSlice

n25 :: V.Vector a -> V.Vector a
n25 = V.unsafeInit

n26 :: V.Vector a -> V.Vector a
n26 = V.unsafeTail

n27 :: Int -> V.Vector a -> V.Vector a
n27 = V.unsafeTake

n28 :: Int -> V.Vector a -> V.Vector a
n28 = V.unsafeDrop

n29 :: V.Vector a
n29 = V.empty

n30 :: a -> V.Vector a
n30 = V.singleton

n31 :: Int -> a -> V.Vector a
n31 = V.replicate

n32 :: Int -> (Int -> a) -> V.Vector a
n32 = V.generate

n33 :: Int -> (a -> a) -> a -> V.Vector a
n33 = V.iterateN

n34 :: Monad m => Int -> m a -> m (V.Vector a)
n34 = V.replicateM

n35 :: Monad m => Int -> (Int -> m a) -> m (V.Vector a)
n35 = V.generateM

n36 :: Monad m => Int -> (a -> m a) -> a -> m (V.Vector a)
n36 = V.iterateNM

n37 :: (b -> Maybe (a, b)) -> b -> V.Vector a
n37 = V.unfoldr

n38 :: Int -> (b -> Maybe (a, b)) -> b -> V.Vector a
n38 = V.unfoldrN

n39 :: Int -> (b -> (a, b)) -> b -> V.Vector a
n39 = V.unfoldrExactN

n40 :: Monad m => (b -> m (Maybe (a, b))) -> b -> m (V.Vector a)
n40 = V.unfoldrM

n41 :: Monad m => Int -> (b -> m (Maybe (a, b))) -> b -> m (V.Vector a)
n41 = V.unfoldrNM

n42 :: Monad m => Int -> (b -> m (a, b)) -> b -> m (V.Vector a)
n42 = V.unfoldrExactNM

n43 :: Int -> (V.Vector a -> a) -> V.Vector a
n43 = V.constructN

n44 :: Int -> (V.Vector a -> a) -> V.Vector a
n44 = V.constructrN

n45 :: Num a => a -> Int -> V.Vector a
n45 = V.enumFromN

n46 :: Num a => a -> a -> Int -> V.Vector a
n46 = V.enumFromStepN

n47 :: Enum a => a -> a -> V.Vector a
n47 = V.enumFromTo

n48 :: Enum a => a -> a -> a -> V.Vector a
n48 = V.enumFromThenTo

n49 :: a -> V.Vector a -> V.Vector a
n49 = V.cons

n50 :: V.Vector a -> a -> V.Vector a
n50 = V.snoc

n51 :: V.Vector a -> V.Vector a -> V.Vector a
n51 = (V.++)

n52 :: [V.Vector a] -> V.Vector a
n52 = V.concat

n53 :: V.Vector a -> V.Vector a
n53 = V.force

n54 :: V.Vector a -> [(Int, a)] -> V.Vector a
n54 = (V.//)

n55 :: V.Vector a -> V.Vector (Int, a) -> V.Vector a
n55 = V.update

n56 :: V.Vector a -> V.Vector Int -> V.Vector a -> V.Vector a
n56 = V.update_

n57 :: V.Vector a -> [(Int, a)] -> V.Vector a
n57 = V.unsafeUpd

n58 :: V.Vector a -> V.Vector (Int, a) -> V.Vector a
n58 = V.unsafeUpdate

n59 :: V.Vector a -> V.Vector Int -> V.Vector a -> V.Vector a
n59 = V.unsafeUpdate_

n60 :: (a -> b -> a) -> V.Vector a -> [(Int, b)] -> V.Vector a
n60 = V.accum

n61 :: (a -> b -> a) -> V.Vector a -> V.Vector (Int, b) -> V.Vector a
n61 = V.accumulate

n62 :: (a -> b -> a) -> V.Vector a -> V.Vector Int -> V.Vector b -> V.Vector a
n62 = V.accumulate_

n63 :: (a -> b -> a) -> V.Vector a -> [(Int, b)] -> V.Vector a
n63 = V.unsafeAccum

n64 :: (a -> b -> a) -> V.Vector a -> V.Vector (Int, b) -> V.Vector a
n64 = V.unsafeAccumulate

n65 :: (a -> b -> a) -> V.Vector a -> V.Vector Int -> V.Vector b -> V.Vector a
n65 = V.unsafeAccumulate_

n66 :: V.Vector a -> V.Vector a
n66 = V.reverse

n67 :: V.Vector a -> V.Vector Int -> V.Vector a
n67 = V.backpermute

n68 :: V.Vector a -> V.Vector Int -> V.Vector a
n68 = V.unsafeBackpermute

n69 :: V.Vector a -> V.Vector (Int, a)
n69 = V.indexed

n70 :: (a -> b) -> V.Vector a -> V.Vector b
n70 = V.map

n71 :: (Int -> a -> b) -> V.Vector a -> V.Vector b
n71 = V.imap

n72 :: (a -> V.Vector b) -> V.Vector a -> V.Vector b
n72 = V.concatMap

n73 :: Monad m => (a -> m b) -> V.Vector a -> m (V.Vector b)
n73 = V.mapM

n74 :: Monad m => (Int -> a -> m b) -> V.Vector a -> m (V.Vector b)
n74 = V.imapM

n75 :: Monad m => (a -> m b) -> V.Vector a -> m ()
n75 = V.mapM_

n76 :: Monad m => (Int -> a -> m b) -> V.Vector a -> m ()
n76 = V.imapM_

n77 :: Monad m => V.Vector a -> (a -> m b) -> m (V.Vector b)
n77 = V.forM

n78 :: Monad m => V.Vector a -> (a -> m b) -> m ()
n78 = V.forM_

n79 :: Monad m => V.Vector a -> (Int -> a -> m b) -> m (V.Vector b)
n79 = V.iforM

n80 :: Monad m => V.Vector a -> (Int -> a -> m b) -> m ()
n80 = V.iforM_

n81 :: (a -> b -> c) -> V.Vector a -> V.Vector b -> V.Vector c
n81 = V.zipWith

n82 :: (a -> b -> c -> d) -> V.Vector a -> V.Vector b -> V.Vector c -> V.Vector d
n82 = V.zipWith3

n83 :: (a -> b -> c -> d -> e) -> V.Vector a -> V.Vector b -> V.Vector c -> V.Vector d -> V.Vector e
n83 = V.zipWith4

n84 :: (a -> b -> c -> d -> e -> f) -> V.Vector a -> V.Vector b -> V.Vector c -> V.Vector d -> V.Vector e -> V.Vector f
n84 = V.zipWith5

n85 :: (a -> b -> c -> d -> e -> f -> g) -> V.Vector a -> V.Vector b -> V.Vector c -> V.Vector d -> V.Vector e -> V.Vector f -> V.Vector g
n85 = V.zipWith6

n86 :: (Int -> a -> b -> c) -> V.Vector a -> V.Vector b -> V.Vector c
n86 = V.izipWith

n87 :: (Int -> a -> b -> c -> d) -> V.Vector a -> V.Vector b -> V.Vector c -> V.Vector d
n87 = V.izipWith3

n88 :: (Int -> a -> b -> c -> d -> e) -> V.Vector a -> V.Vector b -> V.Vector c -> V.Vector d -> V.Vector e
n88 = V.izipWith4

n89 :: (Int -> a -> b -> c -> d -> e -> f) -> V.Vector a -> V.Vector b -> V.Vector c -> V.Vector d -> V.Vector e -> V.Vector f
n89 = V.izipWith5

n90 :: (Int -> a -> b -> c -> d -> e -> f -> g) -> V.Vector a -> V.Vector b -> V.Vector c -> V.Vector d -> V.Vector e -> V.Vector f -> V.Vector g
n90 = V.izipWith6

n91 :: V.Vector a -> V.Vector b -> V.Vector (a, b)
n91 = V.zip

n92 :: V.Vector a -> V.Vector b -> V.Vector c -> V.Vector (a, b, c)
n92 = V.zip3

n93 :: V.Vector a -> V.Vector b -> V.Vector c -> V.Vector d -> V.Vector (a, b, c, d)
n93 = V.zip4

n94 :: V.Vector a -> V.Vector b -> V.Vector c -> V.Vector d -> V.Vector e -> V.Vector (a, b, c, d, e)
n94 = V.zip5

n95 :: V.Vector a -> V.Vector b -> V.Vector c -> V.Vector d -> V.Vector e -> V.Vector f -> V.Vector (a, b, c, d, e, f)
n95 = V.zip6

n96 :: Monad m => (a -> b -> m c) -> V.Vector a -> V.Vector b -> m (V.Vector c)
n96 = V.zipWithM

n97 :: Monad m => (Int -> a -> b -> m c) -> V.Vector a -> V.Vector b -> m (V.Vector c)
n97 = V.izipWithM

n98 :: Monad m => (a -> b -> m c) -> V.Vector a -> V.Vector b -> m ()
n98 = V.zipWithM_

n99 :: Monad m => (Int -> a -> b -> m c) -> V.Vector a -> V.Vector b -> m ()
n99 = V.izipWithM_

n100 :: V.Vector (a, b) -> (V.Vector a, V.Vector b)
n100 = V.unzip

n101 :: V.Vector (a, b, c) -> (V.Vector a, V.Vector b, V.Vector c)
n101 = V.unzip3

n102 :: V.Vector (a, b, c, d) -> (V.Vector a, V.Vector b, V.Vector c, V.Vector d)
n102 = V.unzip4

n103 :: V.Vector (a, b, c, d, e) -> (V.Vector a, V.Vector b, V.Vector c, V.Vector d, V.Vector e)
n103 = V.unzip5

n104 :: V.Vector (a, b, c, d, e, f) -> (V.Vector a, V.Vector b, V.Vector c, V.Vector d, V.Vector e, V.Vector f)
n104 = V.unzip6

n105 :: (a -> Bool) -> V.Vector a -> V.Vector a
n105 = V.filter

n106 :: (Int -> a -> Bool) -> V.Vector a -> V.Vector a
n106 = V.ifilter

n107 :: Monad m => (a -> m Bool) -> V.Vector a -> m (V.Vector a)
n107 = V.filterM

n108 :: Eq a => V.Vector a -> V.Vector a
n108 = V.uniq

n109 :: (a -> Maybe b) -> V.Vector a -> V.Vector b
n109 = V.mapMaybe

n110 :: (Int -> a -> Maybe b) -> V.Vector a -> V.Vector b
n110 = V.imapMaybe

n111 :: Monad m => (a -> m (Maybe b)) -> V.Vector a -> m (V.Vector b)
n111 = V.mapMaybeM

n112 :: Monad m => (Int -> a -> m (Maybe b)) -> V.Vector a -> m (V.Vector b)
n112 = V.imapMaybeM

n113 :: V.Vector (Maybe a) -> V.Vector a
n113 = V.catMaybes

n114 :: (a -> Bool) -> V.Vector a -> V.Vector a
n114 = V.takeWhile

n115 :: (a -> Bool) -> V.Vector a -> V.Vector a
n115 = V.dropWhile

n116 :: (a -> Bool) -> V.Vector a -> (V.Vector a, V.Vector a)
n116 = V.partition

n117 :: (a -> Bool) -> V.Vector a -> (V.Vector a, V.Vector a)
n117 = V.unstablePartition

n118 :: (a -> Either b c) -> V.Vector a -> (V.Vector b, V.Vector c)
n118 = V.partitionWith

n119 :: (a -> Bool) -> V.Vector a -> (V.Vector a, V.Vector a)
n119 = V.span

n120 :: (a -> Bool) -> V.Vector a -> (V.Vector a, V.Vector a)
n120 = V.break

n121 :: (a -> Bool) -> V.Vector a -> (V.Vector a, V.Vector a)
n121 = V.spanR

n122 :: (a -> Bool) -> V.Vector a -> (V.Vector a, V.Vector a)
n122 = V.breakR

n123 :: (a -> a -> Bool) -> V.Vector a -> [V.Vector a]
n123 = V.groupBy

n124 :: Eq a => V.Vector a -> [V.Vector a]
n124 = V.group

n125 :: Eq a => a -> V.Vector a -> Bool
n125 = V.elem

n126 :: Eq a => a -> V.Vector a -> Bool
n126 = V.notElem

n127 :: (a -> Bool) -> V.Vector a -> Maybe a
n127 = V.find

n128 :: (a -> Bool) -> V.Vector a -> Maybe Int
n128 = V.findIndex

n129 :: (a -> Bool) -> V.Vector a -> Maybe Int
n129 = V.findIndexR

n130 :: (a -> Bool) -> V.Vector a -> V.Vector Int
n130 = V.findIndices

n131 :: Eq a => a -> V.Vector a -> Maybe Int
n131 = V.elemIndex

n132 :: Eq a => a -> V.Vector a -> V.Vector Int
n132 = V.elemIndices

n133 :: (a -> b -> a) -> a -> V.Vector b -> a
n133 = V.foldl

n134 :: (a -> a -> a) -> V.Vector a -> a
n134 = V.foldl1

n135 :: (a -> b -> a) -> a -> V.Vector b -> a
n135 = V.foldl'

n136 :: (a -> a -> a) -> V.Vector a -> a
n136 = V.foldl1'

n137 :: (a -> b -> b) -> b -> V.Vector a -> b
n137 = V.foldr

n138 :: (a -> a -> a) -> V.Vector a -> a
n138 = V.foldr1

n139 :: (a -> b -> b) -> b -> V.Vector a -> b
n139 = V.foldr'

n140 :: (a -> a -> a) -> V.Vector a -> a
n140 = V.foldr1'

n141 :: (a -> Int -> b -> a) -> a -> V.Vector b -> a
n141 = V.ifoldl

n142 :: (a -> Int -> b -> a) -> a -> V.Vector b -> a
n142 = V.ifoldl'

n143 :: (Int -> a -> b -> b) -> b -> V.Vector a -> b
n143 = V.ifoldr

n144 :: (Int -> a -> b -> b) -> b -> V.Vector a -> b
n144 = V.ifoldr'

n145 :: Monoid m => (a -> m) -> V.Vector a -> m
n145 = V.foldMap

n146 :: Monoid m => (a -> m) -> V.Vector a -> m
n146 = V.foldMap'

n147 :: (a -> Bool) -> V.Vector a -> Bool
n147 = V.all

n148 :: (a -> Bool) -> V.Vector a -> Bool
n148 = V.any

n149 :: V.Vector Bool -> Bool
n149 = V.and

n150 :: V.Vector Bool -> Bool
n150 = V.or

n151 :: Num a => V.Vector a -> a
n151 = V.sum

n152 :: Num a => V.Vector a -> a
n152 = V.product

n153 :: Ord a => V.Vector a -> a
n153 = V.maximum

n154 :: (a -> a -> Ordering) -> V.Vector a -> a
n154 = V.maximumBy

n155 :: Ord b => (a -> b) -> V.Vector a -> a
n155 = V.maximumOn

n156 :: Ord a => V.Vector a -> a
n156 = V.minimum

n157 :: (a -> a -> Ordering) -> V.Vector a -> a
n157 = V.minimumBy

n158 :: Ord b => (a -> b) -> V.Vector a -> a
n158 = V.minimumOn

n159 :: Ord a => V.Vector a -> Int
n159 = V.minIndex

n160 :: (a -> a -> Ordering) -> V.Vector a -> Int
n160 = V.minIndexBy

n161 :: Ord a => V.Vector a -> Int
n161 = V.maxIndex

n162 :: (a -> a -> Ordering) -> V.Vector a -> Int
n162 = V.maxIndexBy

n163 :: Monad m => (a -> b -> m a) -> a -> V.Vector b -> m a
n163 = V.foldM

n164 :: Monad m => (a -> Int -> b -> m a) -> a -> V.Vector b -> m a
n164 = V.ifoldM

n165 :: Monad m => (a -> b -> m a) -> a -> V.Vector b -> m a
n165 = V.foldM'

n166 :: Monad m => (a -> Int -> b -> m a) -> a -> V.Vector b -> m a
n166 = V.ifoldM'

n167 :: Monad m => (a -> a -> m a) -> V.Vector a -> m a
n167 = V.fold1M

n168 :: Monad m => (a -> a -> m a) -> V.Vector a -> m a
n168 = V.fold1M'

n169 :: Monad m => (a -> b -> m a) -> a -> V.Vector b -> m ()
n169 = V.foldM_

n170 :: Monad m => (a -> Int -> b -> m a) -> a -> V.Vector b -> m ()
n170 = V.ifoldM_

n171 :: Monad m => (a -> b -> m a) -> a -> V.Vector b -> m ()
n171 = V.foldM'_

n172 :: Monad m => (a -> Int -> b -> m a) -> a -> V.Vector b -> m ()
n172 = V.ifoldM'_

n173 :: Monad m => (a -> a -> m a) -> V.Vector a -> m ()
n173 = V.fold1M_

n174 :: Monad m => (a -> a -> m a) -> V.Vector a -> m ()
n174 = V.fold1M'_

n175 :: Monad m => V.Vector (m a) -> m (V.Vector a)
n175 = V.sequence

n176 :: Monad m => V.Vector (m a) -> m ()
n176 = V.sequence_

n177 :: (a -> b -> a) -> a -> V.Vector b -> V.Vector a
n177 = V.prescanl

n178 :: (a -> b -> a) -> a -> V.Vector b -> V.Vector a
n178 = V.prescanl'

n179 :: (a -> b -> a) -> a -> V.Vector b -> V.Vector a
n179 = V.postscanl

n180 :: (a -> b -> a) -> a -> V.Vector b -> V.Vector a
n180 = V.postscanl'

n181 :: (a -> b -> a) -> a -> V.Vector b -> V.Vector a
n181 = V.scanl

n182 :: (a -> b -> a) -> a -> V.Vector b -> V.Vector a
n182 = V.scanl'

n183 :: (a -> a -> a) -> V.Vector a -> V.Vector a
n183 = V.scanl1

n184 :: (a -> a -> a) -> V.Vector a -> V.Vector a
n184 = V.scanl1'

n185 :: (Int -> a -> b -> a) -> a -> V.Vector b -> V.Vector a
n185 = V.iscanl

n186 :: (Int -> a -> b -> a) -> a -> V.Vector b -> V.Vector a
n186 = V.iscanl'

n187 :: (a -> b -> b) -> b -> V.Vector a -> V.Vector b
n187 = V.prescanr

n188 :: (a -> b -> b) -> b -> V.Vector a -> V.Vector b
n188 = V.prescanr'

n189 :: (a -> b -> b) -> b -> V.Vector a -> V.Vector b
n189 = V.postscanr

n190 :: (a -> b -> b) -> b -> V.Vector a -> V.Vector b
n190 = V.postscanr'

n191 :: (a -> b -> b) -> b -> V.Vector a -> V.Vector b
n191 = V.scanr

n192 :: (a -> b -> b) -> b -> V.Vector a -> V.Vector b
n192 = V.scanr'

n193 :: (a -> a -> a) -> V.Vector a -> V.Vector a
n193 = V.scanr1

n194 :: (a -> a -> a) -> V.Vector a -> V.Vector a
n194 = V.scanr1'

n195 :: (Int -> a -> b -> b) -> b -> V.Vector a -> V.Vector b
n195 = V.iscanr

n196 :: (Int -> a -> b -> b) -> b -> V.Vector a -> V.Vector b
n196 = V.iscanr'

n197 :: (a -> b -> Bool) -> V.Vector a -> V.Vector b -> Bool
n197 = V.eqBy

n198 :: (a -> b -> Ordering) -> V.Vector a -> V.Vector b -> Ordering
n198 = V.cmpBy

n199 :: V.Vector a -> [a]
n199 = V.toList

n200 :: [a] -> V.Vector a
n200 = V.fromList

n201 :: Int -> [a] -> V.Vector a
n201 = V.fromListN

type Mutable s = V.MVector s Int

main :: IO ()
main = putStrLn "names"
