-- Made from Data/IntSet.hs of containers 0.7 by
-- scripts/import-containers.sh and scripts/containers.patch (ADR 0199). Do not edit.
--
-- Copyright   :  (c) Daan Leijen 2002
--                (c) Joachim Breitner 2011
-- License     :  BSD-style (see NOTICE)

module Data.IntSet (

              IntSet

            , Key

            , empty
            , singleton
            , fromList
            , fromRange
            , fromAscList
            , fromDistinctAscList

            , insert

            , delete

            , alterF

            , member
            , notMember
            , lookupLT
            , lookupGT
            , lookupLE
            , lookupGE
            , IS.null
            , size
            , isSubsetOf
            , isProperSubsetOf
            , disjoint

            , union
            , unions
            , difference
            , (\\)
            , intersection

            , IS.filter
            , partition

            , takeWhileAntitone
            , dropWhileAntitone
            , spanAntitone

            , split
            , splitMember
            , splitRoot

            , IS.map
            , mapMonotonic

            , IS.foldr
            , IS.foldl
            , IS.foldr'
            , IS.foldl'
            , fold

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

            ) where

import Data.IntSet.Internal as IS
