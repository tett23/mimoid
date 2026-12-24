{-# LANGUAGE FlexibleContexts, RankNTypes #-}
module Main where

import Control.Monad.ST (ST)
import Data.Array.IArray (Array, IArray, Ix)
import Data.Array.IO (IOArray, IOUArray)
import qualified Data.Array.IO.Safe
import Data.Array.MArray (MArray)
import qualified Data.Array.MArray.Safe
import Data.Array.ST (STArray, STUArray)
import qualified Data.Array.ST.Safe
import Data.Array.Unboxed (UArray)
import qualified Data.Array.IArray as I
import qualified Data.Array.MArray as M
import qualified Data.Array.ST as S
import qualified Data.Array.Unsafe as U
import qualified Data.Array.Base as B
import qualified GHC.IOArray as O

-- The public names that work on unboxed and mutable arrays, with the types that GHC shows.
n0 :: (IArray a e, Ix i) => (i, i) -> [(i, e)] -> a i e
n0 = I.array
n1 :: (IArray a e, Ix i) => (i, i) -> [e] -> a i e
n1 = I.listArray
n2 :: (IArray a e, Ix i) => (e -> e' -> e) -> e -> (i, i) -> [(i, e')] -> a i e
n2 = I.accumArray
n3 :: (IArray a e, Ix i) => (i, i) -> (i -> e) -> a i e
n3 = I.genArray
n4 :: (IArray a e, Ix i) => a i e -> i -> e
n4 = (I.!)
n5 :: (IArray a e, Ix i) => a i e -> i -> Maybe e
n5 = (I.!?)
n6 :: (IArray a e, Ix i) => a i e -> (i, i)
n6 = I.bounds
n7 :: (IArray a e, Ix i) => a i e -> [i]
n7 = I.indices
n8 :: (IArray a e, Ix i) => a i e -> [e]
n8 = I.elems
n9 :: (IArray a e, Ix i) => a i e -> [(i, e)]
n9 = I.assocs
n10 :: (IArray a e, Ix i) => (e -> b -> b) -> b -> a i e -> b
n10 = I.foldrArray
n11 :: (IArray a e, Ix i) => (b -> e -> b) -> b -> a i e -> b
n11 = I.foldlArray'
n12 :: (IArray a e, Ix i) => (b -> e -> b) -> b -> a i e -> b
n12 = I.foldlArray
n13 :: (IArray a e, Ix i) => (e -> b -> b) -> b -> a i e -> b
n13 = I.foldrArray'
n14 :: (IArray a e, Ix i, Applicative f) => (e -> f b) -> a i e -> f ()
n14 = I.traverseArray_
n15 :: (IArray a e, Ix i, Applicative f) => a i e -> (e -> f b) -> f ()
n15 = I.forArray_
n16 :: (IArray a e, Ix i, Monad m) => (b -> e -> m b) -> b -> a i e -> m b
n16 = I.foldlArrayM'
n17 :: (IArray a e, Ix i, Monad m) => (e -> b -> m b) -> b -> a i e -> m b
n17 = I.foldrArrayM'
n18 :: (IArray a e, Ix i) => a i e -> [(i, e)] -> a i e
n18 = (I.//)
n19 :: (IArray a e, Ix i) => (e -> e' -> e) -> a i e -> [(i, e')] -> a i e
n19 = I.accum
n20 :: (IArray a e', IArray a e, Ix i) => (e' -> e) -> a i e' -> a i e
n20 = I.amap
n21 :: (IArray a e, Ix i, Ix j) => (i, i) -> (i -> j) -> a j e -> a i e
n21 = I.ixmap
n22 :: (MArray a e m, Ix i) => (i, i) -> e -> m (a i e)
n22 = M.newArray
n23 :: (MArray a e m, Ix i) => (i, i) -> m (a i e)
n23 = M.newArray_
n24 :: (MArray a e m, Ix i) => (i, i) -> [e] -> m (a i e)
n24 = M.newListArray
n25 :: (MArray a e m, Ix i) => (i, i) -> (i -> m e) -> m (a i e)
n25 = M.newGenArray
n26 :: (MArray a e m, Ix i) => a i e -> i -> m e
n26 = M.readArray
n27 :: (MArray a e m, Ix i) => a i e -> i -> e -> m ()
n27 = M.writeArray
n28 :: (MArray a e m, Ix i) => a i e -> i -> (e -> e) -> m ()
n28 = M.modifyArray
n29 :: (MArray a e m, Ix i) => a i e -> i -> (e -> e) -> m ()
n29 = M.modifyArray'
n30 :: (MArray a e m, Ix i) => (b -> e -> b) -> b -> a i e -> m b
n30 = M.foldlMArray'
n31 :: (MArray a e m, Ix i) => (e -> b -> b) -> b -> a i e -> m b
n31 = M.foldrMArray'
n32 :: (MArray a e m, Ix i) => (e -> m b) -> a i e -> m ()
n32 = M.mapMArrayM_
n33 :: (MArray a e m, Ix i) => a i e -> (e -> m b) -> m ()
n33 = M.forMArrayM_
n34 :: (MArray a e m, Ix i) => (b -> e -> m b) -> b -> a i e -> m b
n34 = M.foldlMArrayM'
n35 :: (MArray a e m, Ix i) => (e -> b -> m b) -> b -> a i e -> m b
n35 = M.foldrMArrayM'
n36 :: (MArray a e' m, MArray a e m, Ix i) => (e' -> e) -> a i e' -> m (a i e)
n36 = M.mapArray
n37 :: (MArray a e m, Ix i, Ix j) => (i, i) -> (i -> j) -> a j e -> m (a i e)
n37 = M.mapIndices
n38 :: (MArray a e m, Ix i) => a i e -> m (i, i)
n38 = M.getBounds
n39 :: (MArray a e m, Ix i) => a i e -> m [e]
n39 = M.getElems
n40 :: (MArray a e m, Ix i) => a i e -> m [(i, e)]
n40 = M.getAssocs
n41 :: (Ix i, MArray a e m, IArray b e) => a i e -> m (b i e)
n41 = M.freeze
n42 :: (Ix i, IArray a e, MArray b e m) => a i e -> m (b i e)
n42 = M.thaw
n43 :: (forall s. ST s (STArray s i e)) -> Array i e
n43 = S.runSTArray
n44 :: (forall s. ST s (STUArray s i e)) -> UArray i e
n44 = S.runSTUArray
n45 :: STUArray s ix a -> ST s (STUArray s ix b)
n45 = U.castSTUArray
n46 :: IOUArray ix a -> IO (IOUArray ix b)
n46 = U.castIOUArray
n47 :: (Ix i, MArray a e m, IArray b e) => a i e -> m (b i e)
n47 = U.unsafeFreeze
n48 :: (Ix i, IArray a e, MArray b e m) => a i e -> m (b i e)
n48 = U.unsafeThaw
n49 :: (IArray a e, Ix i) => a i e -> Int
n49 = B.numElements
n50 :: (IArray a e, Ix i) => (i, i) -> [(Int, e)] -> a i e
n50 = B.unsafeArray
n51 :: (IArray a e, Ix i) => a i e -> Int -> e
n51 = B.unsafeAt
n52 :: (IArray a e, Ix i) => a i e -> [(Int, e)] -> a i e
n52 = B.unsafeReplace
n53 :: (IArray a e, Ix i) => (e -> e' -> e) -> a i e -> [(Int, e')] -> a i e
n53 = B.unsafeAccum
n54 :: (IArray a e, Ix i) => (e -> e' -> e) -> e -> (i, i) -> [(Int, e')] -> a i e
n54 = B.unsafeAccumArray
n55 :: (MArray a e m, Ix i) => a i e -> m Int
n55 = B.getNumElements
n56 :: (MArray a e m, Ix i) => (i, i) -> m (a i e)
n56 = B.unsafeNewArray_
n57 :: (MArray a e m, Ix i) => a i e -> Int -> m e
n57 = B.unsafeRead
n58 :: (MArray a e m, Ix i) => a i e -> Int -> e -> m ()
n58 = B.unsafeWrite
n59 :: Ix i => (i, i) -> Int
n59 = B.safeRangeSize
n60 :: Ix i => (i, i) -> Int -> i -> Int
n60 = B.safeIndex
n61 :: STUArray s i e -> ST s (UArray i e)
n61 = B.unsafeFreezeSTUArray
n62 :: UArray i e -> ST s (STUArray s i e)
n62 = B.unsafeThawSTUArray
n63 :: STUArray s i e -> ST s (UArray i e)
n63 = B.freezeSTUArray
n64 :: UArray i e -> ST s (STUArray s i e)
n64 = B.thawSTUArray
n65 :: (IArray a e, Ix i, Show i, Show e) => Int -> a i e -> ShowS
n65 = B.showsIArray
n66 :: (IArray UArray e, Ix i, Eq e) => UArray i e -> UArray i e -> Bool
n66 = B.eqUArray
n67 :: (IArray UArray e, Ix i, Ord e) => UArray i e -> UArray i e -> Ordering
n67 = B.cmpUArray
n68 :: Ix i => (i, i) -> e -> IO (IOArray i e)
n68 = O.newIOArray
n69 :: IOArray i e -> Int -> IO e
n69 = O.unsafeReadIOArray
n70 :: IOArray i e -> Int -> e -> IO ()
n70 = O.unsafeWriteIOArray
n71 :: Ix i => IOArray i e -> i -> IO e
n71 = O.readIOArray
n72 :: Ix i => IOArray i e -> i -> e -> IO ()
n72 = O.writeIOArray
n73 :: IOArray i e -> (i, i)
n73 = O.boundsIOArray

main :: IO ()
main = putStrLn "names"
