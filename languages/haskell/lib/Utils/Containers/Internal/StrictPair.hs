-- Made from Utils/Containers/Internal/StrictPair.hs of containers 0.7 by
-- scripts/import-containers.sh and scripts/containers.patch (ADR 0199). Do not edit.
--

module Utils.Containers.Internal.StrictPair (StrictPair(..), toPair) where

data StrictPair a b = !a :*: !b

infixr 1 :*:

toPair :: StrictPair a b -> (a, b)
toPair (x :*: y) = (x, y)
{-# INLINE toPair #-}
