-- Foreign.C.ConstPtr (ADR 0184).
module Foreign.C.ConstPtr
  ( ConstPtr (..)
  ) where

import Foreign.Ptr (Ptr, castPtr)
import Foreign.Storable (Storable (..))

newtype ConstPtr a = ConstPtr { unConstPtr :: Ptr a }

instance Storable (ConstPtr a) where
  sizeOf _ = 8
  alignment _ = 8
  peek p = fmap ConstPtr (peek (castPtr p))
  poke p (ConstPtr x) = poke (castPtr p) x

instance Eq (ConstPtr a) where
  ConstPtr a == ConstPtr b = a == b

instance Ord (ConstPtr a) where
  compare (ConstPtr a) (ConstPtr b) = compare a b

instance Show (ConstPtr a) where
  showsPrec d (ConstPtr p) = showParen (d > 10) (showString "ConstPtr " . showsPrec 11 p)
