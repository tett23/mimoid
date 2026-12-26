-- Made from Data/Map/Strict.hs of containers 0.7 by
-- scripts/import-containers.sh and scripts/containers.patch (ADR 0199). Do not edit.
--
-- Copyright   :  (c) Daan Leijen 2002
--                (c) Andriy Palamarchuk 2008
-- License     :  BSD-style (see NOTICE)

{-# LANGUAGE BangPatterns #-}

module Data.Map.Strict
    (
    Map

    , empty
    , singleton
    , fromSet
    , fromArgSet

    , fromList
    , fromListWith
    , fromListWithKey

    , fromAscList
    , fromAscListWith
    , fromAscListWithKey
    , fromDistinctAscList

    , fromDescList
    , fromDescListWith
    , fromDescListWithKey
    , fromDistinctDescList

    , insert
    , insertWith
    , insertWithKey
    , insertLookupWithKey

    , delete
    , adjust
    , adjustWithKey
    , update
    , updateWithKey
    , updateLookupWithKey
    , alter
    , alterF

    , lookup
    , (!?)
    , (!)
    , findWithDefault
    , member
    , notMember
    , lookupLT
    , lookupGT
    , lookupLE
    , lookupGE

    , null
    , size

    , union
    , unionWith
    , unionWithKey
    , unions
    , unionsWith

    , difference
    , (\\)
    , differenceWith
    , differenceWithKey

    , intersection
    , intersectionWith
    , intersectionWithKey

    , disjoint

    , compose

    , mergeWithKey

    , map
    , mapWithKey
    , traverseWithKey
    , traverseMaybeWithKey
    , mapAccum
    , mapAccumWithKey
    , mapAccumRWithKey
    , mapKeys
    , mapKeysWith
    , mapKeysMonotonic

    , foldr
    , foldl
    , foldrWithKey
    , foldlWithKey
    , foldMapWithKey

    , foldr'
    , foldl'
    , foldrWithKey'
    , foldlWithKey'

    , elems
    , keys
    , assocs
    , keysSet
    , argSet

    , toList

    , toAscList
    , toDescList

    , filter
    , filterWithKey
    , restrictKeys
    , withoutKeys
    , partition
    , partitionWithKey

    , takeWhileAntitone
    , dropWhileAntitone
    , spanAntitone

    , mapMaybe
    , mapMaybeWithKey
    , mapEither
    , mapEitherWithKey

    , split
    , splitLookup
    , splitRoot

    , isSubmapOf, isSubmapOfBy
    , isProperSubmapOf, isProperSubmapOfBy

    , lookupIndex
    , findIndex
    , elemAt
    , updateAt
    , deleteAt
    , take
    , drop
    , splitAt

    , lookupMin
    , lookupMax
    , findMin
    , findMax
    , deleteMin
    , deleteMax
    , deleteFindMin
    , deleteFindMax
    , updateMin
    , updateMax
    , updateMinWithKey
    , updateMaxWithKey
    , minView
    , maxView
    , minViewWithKey
    , maxViewWithKey

    , valid
    ) where

import Data.Map.Strict.Internal
import Prelude ()
