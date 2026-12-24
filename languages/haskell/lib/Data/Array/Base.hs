-- The part of Data.Array.Base that alex uses, until the second stage of ADR 0205 brings the
-- classes of the package array.
module Data.Array.Base (unsafeAt) where

import GHC.Arr (unsafeAt)
