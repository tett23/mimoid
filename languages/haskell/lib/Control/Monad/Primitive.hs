{-# LANGUAGE MagicHash, TypeFamilies, UnboxedTuples #-}
-- `Control.Monad.Primitive` with the names of primitive 0.9.1.0 that ADR 0206 lists. The
-- instances of the monad transformers are in the modules below this one. A program loads them
-- with the transformer.
module Control.Monad.Primitive
  ( PrimMonad (..)
  , PrimBase (..)
  , RealWorld
  , primitive_
  , stToPrim
  , ioToPrim
  , primToPrim
  , primToST
  , primToIO
  , unsafePrimToPrim
  , unsafePrimToST
  , unsafePrimToIO
  , unsafeInlineST
  , unsafeInlineIO
  ) where

import GHC.Exts (RealWorld, State#, realWorld#)
import GHC.ST (ST (..))

prim'unsafeCoerce :: a -> b

class Monad m => PrimMonad m where
  type PrimState m
  primitive :: (State# (PrimState m) -> (# State# (PrimState m), a #)) -> m a

class PrimMonad m => PrimBase m where
  internal :: m a -> State# (PrimState m) -> (# State# (PrimState m), a #)

instance PrimMonad IO where
  type PrimState IO = RealWorld
  {-# INLINE primitive #-}
  primitive = IO

instance PrimBase IO where
  {-# INLINE internal #-}
  internal (IO f) = f

instance PrimMonad (ST s) where
  type PrimState (ST s) = s
  {-# INLINE primitive #-}
  primitive = ST

instance PrimBase (ST s) where
  {-# INLINE internal #-}
  internal (ST f) = f

primitive_ :: PrimMonad m => (State# (PrimState m) -> State# (PrimState m)) -> m ()
primitive_ f = primitive (\s -> case f s of s1 -> (# s1, () #))
{-# INLINE primitive_ #-}

primToPrim :: (PrimBase m1, PrimMonad m2, PrimState m1 ~ PrimState m2) => m1 a -> m2 a
primToPrim m = primitive (internal m)
{-# INLINE primToPrim #-}

primToIO :: (PrimBase m, PrimState m ~ RealWorld) => m a -> IO a
primToIO m = primitive (internal m)

primToST :: PrimBase m => m a -> ST (PrimState m) a
primToST m = primitive (internal m)

ioToPrim :: (PrimMonad m, PrimState m ~ RealWorld) => IO a -> m a
ioToPrim (IO f) = primitive f

stToPrim :: PrimMonad m => ST (PrimState m) a -> m a
stToPrim (ST f) = primitive f
{-# INLINE stToPrim #-}

unsafePrimToPrim :: (PrimBase m1, PrimMonad m2) => m1 a -> m2 a
unsafePrimToPrim m = primitive (prim'unsafeCoerce (internal m))

unsafePrimToST :: PrimBase m => m a -> ST s a
unsafePrimToST = unsafePrimToPrim

unsafePrimToIO :: PrimBase m => m a -> IO a
unsafePrimToIO = unsafePrimToPrim

unsafeInlineIO :: IO a -> a
unsafeInlineIO (IO f) = case f realWorld# of (# _, x #) -> x

unsafeInlineST :: ST s a -> a
unsafeInlineST m = unsafeInlineIO (unsafePrimToIO m)
