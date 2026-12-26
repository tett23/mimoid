-- Made from Data/Set.hs of containers 0.7 by
-- scripts/import-containers.sh and scripts/containers.patch (ADR 0199). Do not edit.
--
-- Copyright   :  (c) Daan Leijen 2002
-- License     :  BSD-style (see NOTICE)

module Data.Set (

              Set

            , empty
            , singleton
            , fromList
            , fromAscList
            , fromDescList
            , fromDistinctAscList
            , fromDistinctDescList
            , powerSet

            , insert

            , delete

            , alterF

            , member
            , notMember
            , lookupLT
            , lookupGT
            , lookupLE
            , lookupGE
            , S.null
            , size
            , isSubsetOf
            , isProperSubsetOf
            , disjoint

            , union
            , unions
            , difference
            , (\\)
            , intersection
            , cartesianProduct
            , disjointUnion

            , S.filter
            , takeWhileAntitone
            , dropWhileAntitone
            , spanAntitone
            , partition
            , split
            , splitMember
            , splitRoot

            , lookupIndex
            , findIndex
            , elemAt
            , deleteAt
            , S.take
            , S.drop
            , S.splitAt

            , S.map
            , mapMonotonic

            , S.foldr
            , S.foldl
            , S.foldr'
            , S.foldl'
            , fold

            , lookupMin
            , lookupMax
            , findMin
            , findMax
            , deleteMin
            , deleteMax
            , deleteFindMin
            , deleteFindMax
            , maxView
            , minView

            , elems
            , toList
            , toAscList
            , toDescList

            , showTree
            , showTreeWith
            , valid

            ) where

import Data.Set.Internal as S
