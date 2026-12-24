-- The static pointers of GHC.StaticPtr, and the function that `static` uses (ADR 0183).
module GHC.StaticPtr.Internal
  ( StaticPtr
  , deRefStaticPtr
  , StaticKey
  , staticKey
  , StaticPtrInfo (..)
  , staticPtrInfo
  , IsStatic (..)
  , staticPtrAt
  ) where

import Data.Word (Word64)

-- The number of the module, and the number of the `static` in it.
data StaticKey = StaticKey !Word64 !Word64
  deriving (Eq, Ord)

-- 32 hexadecimal digits, as the Fingerprint of GHC.
instance Show StaticKey where
  showsPrec _ (StaticKey a b) = hex 16 a . hex 16 b

hex :: Int -> Word64 -> ShowS
hex 0 _ = id
hex k n = hex (k - 1) (n `div` 16) . (("0123456789abcdef" !! fromIntegral (n `mod` 16)) :)

data StaticPtr a = StaticPtr StaticKey StaticPtrInfo a

data StaticPtrInfo = StaticPtrInfo
  { spInfoUnitId :: String
  , spInfoModuleName :: String
  , spInfoSrcLoc :: (Int, Int)
  }
  deriving (Show)

class IsStatic p where
  fromStaticPtr :: StaticPtr a -> p a

instance IsStatic StaticPtr where
  fromStaticPtr p = p

deRefStaticPtr :: StaticPtr a -> a
deRefStaticPtr (StaticPtr _ _ v) = v

staticKey :: StaticPtr a -> StaticKey
staticKey (StaticPtr k _ _) = k

staticPtrInfo :: StaticPtr a -> StaticPtrInfo
staticPtrInfo (StaticPtr _ i _) = i

staticPtrAt :: String -> Word64 -> Word64 -> Int -> Int -> a -> StaticPtr a
staticPtrAt m k n line column v =
  StaticPtr (StaticKey k n) (StaticPtrInfo "main" m (line, column)) v
