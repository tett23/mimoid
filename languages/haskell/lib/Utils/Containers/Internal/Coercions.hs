-- Made from Utils/Containers/Internal/Coercions.hs of containers 0.7 by
-- scripts/import-containers.sh and scripts/containers.patch (ADR 0199). Do not edit.
--

{-# OPTIONS_HADDOCK hide #-}

module Utils.Containers.Internal.Coercions where

infixl 8 .#

(.#) :: (b -> c) -> (a -> b) -> a -> c
(.#) = (.)

{-# INLINE (.#) #-}

infix 9 .^#

(.^#) :: (a -> c -> d) -> (b -> c) -> (a -> b -> d)
(f .^# g) x y = f x (g y)

{-# INLINE (.^#) #-}
