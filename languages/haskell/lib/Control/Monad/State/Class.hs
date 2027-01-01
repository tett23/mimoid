-- Made from Control/Monad/State/Class.hs of mtl 2.3.1 by
-- scripts/import-mtl.sh and scripts/mtl.patch (ADR 0211). Do not edit.
--
-- Copyright   :  (c) Andy Gill 2001,
--                (c) Oregon Graduate Institute of Science and Technology, 2001
-- License     :  BSD-style (see NOTICE)
{-# LANGUAGE Safe #-}
{-# LANGUAGE FunctionalDependencies #-}
{-# LANGUAGE FlexibleInstances #-}
{-# LANGUAGE MultiParamTypeClasses #-}
{-# LANGUAGE UndecidableInstances #-}
{-# OPTIONS_GHC -Wno-redundant-constraints #-}

module Control.Monad.State.Class (
    MonadState(..),
    modify,
    modify',
    gets
  ) where

import qualified Control.Monad.Trans.State.Lazy as Lazy
import qualified Control.Monad.Trans.State.Strict as Strict
import Control.Monad.Trans.Class (lift)
import Data.Functor.Identity (Identity)

class Monad m => MonadState s m | m -> s where
    get :: m s
    get = state (\s -> (s, s))

    put :: s -> m ()
    put s = state (\_ -> ((), s))

    state :: (s -> (a, s)) -> m a
    state f = do
      s <- get
      let ~(a, s') = f s
      put s'
      return a
    {-# MINIMAL state | get, put #-}

{-# SPECIALIZE modify :: (s -> s) -> Strict.StateT s Identity () #-}
{-# SPECIALIZE modify :: (s -> s) -> Lazy.StateT s Identity () #-}
modify :: MonadState s m => (s -> s) -> m ()
modify f = state (\s -> ((), f s))

{-# MIMOID_SPECIALIZE modify' :: (s -> s) -> Strict.StateT s Identity () = modifyIdentity' #-}
{-# SPECIALIZE modify' :: (s -> s) -> Lazy.StateT s Identity () #-}
modify' :: MonadState s m => (s -> s) -> m ()
modify' f = do
  s' <- get
  put $! f s'

{-# SPECIALIZE gets :: (s -> a) -> Strict.StateT s Identity a #-}
{-# SPECIALIZE gets :: (s -> a) -> Lazy.StateT s Identity a #-}
gets :: MonadState s m => (s -> a) -> m a
gets f = do
    s <- get
    return (f s)

instance Monad m => MonadState s (Lazy.StateT s m) where
    get = Lazy.get
    put = Lazy.put
    state = Lazy.state

instance Monad m => MonadState s (Strict.StateT s m) where
    get = Strict.get
    put = Strict.put
    state = Strict.state

modifyIdentity' :: (s -> s) -> Strict.StateT s Identity ()
modifyIdentity' = Strict.modify'
