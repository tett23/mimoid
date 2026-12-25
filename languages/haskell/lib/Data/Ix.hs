-- Data.Ix (ADR 0205): the names of base. The class is in GHC.Ix.
module Data.Ix (Ix (range, index, inRange, rangeSize)) where

import Data.Functor.Const (Const (..))
import Data.Functor.Identity (Identity (..))
import Data.Ord (Down (..))
import Data.Tuple (Solo (..))
import GHC.Ix (Ix (..))

instance Ix a => Ix (Const a b) where
  range (Const l, Const h) = map Const (range (l, h))
  index (Const l, Const h) (Const i) = index (l, h) i
  unsafeIndex (Const l, Const h) (Const i) = unsafeIndex (l, h) i
  inRange (Const l, Const h) (Const i) = inRange (l, h) i
  rangeSize (Const l, Const h) = rangeSize (l, h)
  unsafeRangeSize (Const l, Const h) = unsafeRangeSize (l, h)

instance Ix a => Ix (Identity a) where
  range (Identity l, Identity h) = map Identity (range (l, h))
  index (Identity l, Identity h) (Identity i) = index (l, h) i
  unsafeIndex (Identity l, Identity h) (Identity i) = unsafeIndex (l, h) i
  inRange (Identity l, Identity h) (Identity i) = inRange (l, h) i
  rangeSize (Identity l, Identity h) = rangeSize (l, h)
  unsafeRangeSize (Identity l, Identity h) = unsafeRangeSize (l, h)

instance Ix a => Ix (Down a) where
  range (Down l, Down h) = map Down (range (l, h))
  index (Down l, Down h) (Down i) = index (l, h) i
  unsafeIndex (Down l, Down h) (Down i) = unsafeIndex (l, h) i
  inRange (Down l, Down h) (Down i) = inRange (l, h) i
  rangeSize (Down l, Down h) = rangeSize (l, h)
  unsafeRangeSize (Down l, Down h) = unsafeRangeSize (l, h)

instance Ix a => Ix (Solo a) where
  range (MkSolo l, MkSolo h) = map MkSolo (range (l, h))
  index (MkSolo l, MkSolo h) (MkSolo i) = index (l, h) i
  unsafeIndex (MkSolo l, MkSolo h) (MkSolo i) = unsafeIndex (l, h) i
  inRange (MkSolo l, MkSolo h) (MkSolo i) = inRange (l, h) i
  rangeSize (MkSolo l, MkSolo h) = rangeSize (l, h)
  unsafeRangeSize (MkSolo l, MkSolo h) = unsafeRangeSize (l, h)
