-- Made from Utils/Containers/Internal/PtrEquality.hs of containers 0.7 by
-- scripts/import-containers.sh and scripts/containers.patch (ADR 0199). Do not edit.
--

{-# OPTIONS_HADDOCK hide #-}

module Utils.Containers.Internal.PtrEquality (ptrEq, hetPtrEq) where

ptrEq :: a -> a -> Bool

hetPtrEq :: a -> b -> Bool

ptrEq _ _ = False
hetPtrEq _ _ = False

{-# INLINE ptrEq #-}
{-# INLINE hetPtrEq #-}

infix 4 `ptrEq`
infix 4 `hetPtrEq`
