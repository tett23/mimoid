-- Made from Data/Sequence.hs of containers 0.7 by
-- scripts/import-containers.sh and scripts/containers.patch (ADR 0199). Do not edit.
--
-- Copyright   :  (c) Ross Paterson 2005
--                (c) Louis Wasserman 2009
--                (c) Bertram Felgenhauer, David Feuer, Ross Paterson, and
--                    Milan Straka 2014
-- License     :  BSD-style (see NOTICE)

module Data.Sequence (

    Seq (Empty, (:<|), (:|>)),

    empty,
    singleton,
    (<|),
    (|>),
    (><),
    fromList,
    fromFunction,
    fromArray,
    replicate,
    replicateA,
    replicateM,
    cycleTaking,
    iterateN,
    unfoldr,
    unfoldl,

    null,
    length,
    ViewL(..),
    viewl,
    ViewR(..),
    viewr,
    scanl,
    scanl1,
    scanr,
    scanr1,
    tails,
    inits,
    chunksOf,
    takeWhileL,
    takeWhileR,
    dropWhileL,
    dropWhileR,
    spanl,
    spanr,
    breakl,
    breakr,
    partition,
    filter,
    sort,
    sortBy,
    sortOn,
    unstableSort,
    unstableSortBy,
    unstableSortOn,
    lookup,
    (!?),
    index,
    adjust,
    adjust',
    update,
    take,
    drop,
    insertAt,
    deleteAt,
    splitAt,
    elemIndexL,
    elemIndicesL,
    elemIndexR,
    elemIndicesR,
    findIndexL,
    findIndicesL,
    findIndexR,
    findIndicesR,
    foldMapWithIndex,
    foldlWithIndex,
    foldrWithIndex,
    mapWithIndex,
    traverseWithIndex,
    reverse,
    intersperse,
    zip,
    zipWith,
    zip3,
    zipWith3,
    zip4,
    zipWith4,
    unzip,
    unzipWith
    ) where

import Data.Sequence.Internal
import Data.Sequence.Internal.Sorting
import Prelude ()
