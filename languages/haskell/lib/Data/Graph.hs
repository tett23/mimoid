-- Strongly connected components via Tarjan's algorithm (ADR 0135).
module Data.Graph
  ( SCC (..)
  , stronglyConnComp
  , flattenSCC
  , flattenSCCs
  ) where

import Prelude
import Data.Array (Array, listArray, (!))
import qualified Data.IntMap.Strict as IM
import qualified Data.IntSet as IS
import qualified Data.Map.Strict as M
import Data.Maybe (fromMaybe, mapMaybe)

data SCC vertex
  = AcyclicSCC vertex
  | CyclicSCC [vertex]
  deriving (Eq, Show)

instance Functor SCC where
  fmap f (AcyclicSCC v) = AcyclicSCC (f v)
  fmap f (CyclicSCC vs) = CyclicSCC (map f vs)

flattenSCC :: SCC vertex -> [vertex]
flattenSCC (AcyclicSCC v) = [v]
flattenSCC (CyclicSCC vs) = vs

flattenSCCs :: [SCC vertex] -> [vertex]
flattenSCCs = concatMap flattenSCC

data TarjanState node = TarjanState
  { tsNextIdx :: Int
  , tsIndex :: IM.IntMap Int
  , tsLow :: IM.IntMap Int
  , tsOnStack :: IS.IntSet
  , tsStack :: [Int]
  , tsSccs :: [SCC node]
  }

stronglyConnComp :: Ord key => [(node, key, [key])] -> [SCC node]
stronglyConnComp [] = []
stronglyConnComp triples =
  let n = length triples
      indexed = zip [0 .. n - 1] triples
      keyToId = M.fromList [(k, i) | (i, (_, k, _)) <- indexed]
      nodes = listArray (0, n - 1) [node | (node, _, _) <- triples]
      adj = listArray (0, n - 1) [mapMaybe (`M.lookup` keyToId) ks | (_, _, ks) <- triples]
      initState = TarjanState 0 IM.empty IM.empty IS.empty [] []
      finalState = foldl (\st v -> case IM.lookup v (tsIndex st) of Nothing -> strongConnect nodes adj v st; Just _ -> st) initState [0 .. n - 1]
  in reverse (tsSccs finalState)

lookupInt :: Int -> IM.IntMap Int -> Int
lookupInt k m = fromMaybe 0 (IM.lookup k m)

strongConnect :: Array Int node -> Array Int [Int] -> Int -> TarjanState node -> TarjanState node
strongConnect nodes adj v st0 =
  let idx = tsNextIdx st0
      st1 = TarjanState
        (idx + 1)
        (IM.insert v idx (tsIndex st0))
        (IM.insert v idx (tsLow st0))
        (IS.insert v (tsOnStack st0))
        (v : tsStack st0)
        (tsSccs st0)
      st2 = foldl (visitEdge nodes adj v) st1 (adj ! v)
      vIdx = lookupInt v (tsIndex st2)
      vLow = lookupInt v (tsLow st2)
  in if vLow == vIdx
       then popScc nodes adj v st2
       else st2

visitEdge :: Array Int node -> Array Int [Int] -> Int -> TarjanState node -> Int -> TarjanState node
visitEdge nodes adj v st w =
  case IM.lookup w (tsIndex st) of
    Nothing ->
      let st' = strongConnect nodes adj w st
          vLow = lookupInt v (tsLow st')
          wLow = lookupInt w (tsLow st')
      in st' { tsLow = IM.insert v (min vLow wLow) (tsLow st') }
    Just wIdx ->
      if IS.member w (tsOnStack st)
        then
          let vLow = lookupInt v (tsLow st)
          in st { tsLow = IM.insert v (min vLow wIdx) (tsLow st) }
        else st

popScc :: Array Int node -> Array Int [Int] -> Int -> TarjanState node -> TarjanState node
popScc nodes adj v st =
  let (compIds, restStack, onStack') = popUntil v (tsStack st) (tsOnStack st) []
      scc = case compIds of
        [u] -> if elem u (adj ! u)
                 then CyclicSCC [nodes ! u]
                 else AcyclicSCC (nodes ! u)
        us -> CyclicSCC (map (nodes !) us)
  in st { tsStack = restStack, tsOnStack = onStack', tsSccs = scc : tsSccs st }

popUntil :: Int -> [Int] -> IS.IntSet -> [Int] -> ([Int], [Int], IS.IntSet)
popUntil _ [] onStk acc = (acc, [], onStk)
popUntil target (x:xs) onStk acc =
  let onStk' = IS.delete x onStk
      acc' = x : acc
  in if x == target
       then (acc', xs, onStk')
       else popUntil target xs onStk' acc'
