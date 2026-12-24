-- Data.Proxy (ADR 0069).
module Data.Proxy (Proxy (..)) where

-- The instances are written out, because they need nothing of `t`.
data Proxy t = Proxy

instance Eq (Proxy s) where
  _ == _ = True

instance Ord (Proxy s) where
  compare _ _ = EQ

instance Show (Proxy s) where
  showsPrec _ _ = showString "Proxy"

instance Enum (Proxy s) where
  succ _ = error "Proxy.succ"
  pred _ = error "Proxy.pred"
  fromEnum _ = 0
  toEnum 0 = Proxy
  toEnum _ = error "Proxy.toEnum: 0 expected"
  enumFromThenTo _ _ _ = [Proxy]
  enumFromThen _ _ = [Proxy]
  enumFromTo _ _ = [Proxy]
  enumFrom _ = [Proxy]

instance Bounded (Proxy t) where
  minBound = Proxy
  maxBound = Proxy

instance Functor Proxy where
  fmap _ Proxy = Proxy

instance Applicative Proxy where
  pure _ = Proxy
  _ <*> _ = Proxy

instance Monad Proxy where
  _ >>= _ = Proxy

instance Semigroup (Proxy s) where
  _ <> _ = Proxy

instance Monoid (Proxy s) where
  mempty = Proxy
  mconcat _ = Proxy

instance Foldable Proxy where
  foldMap _ _ = mempty
  fold _ = mempty
  foldr _ z _ = z
  foldl _ z _ = z
  foldl1 _ _ = error "foldl1: Proxy"
  foldr1 _ _ = error "foldr1: Proxy"
  length _ = 0
  null _ = True
  elem _ _ = False
  sum _ = 0
  product _ = 1

instance Traversable Proxy where
  traverse _ _ = pure Proxy
  sequenceA _ = pure Proxy
  mapM _ _ = return Proxy
  sequence _ = return Proxy
