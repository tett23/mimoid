-- Made from Control/Monad/Trans/State/Strict.hs of transformers 0.6.1.1 by
-- scripts/import-transformers.sh and scripts/transformers.patch (ADR 0201). Do not edit.
--
-- Copyright   :  (c) Andy Gill 2001,
--                (c) Oregon Graduate Institute of Science and Technology, 2001
-- License     :  BSD-style (see NOTICE)

module Control.Monad.Trans.State.Strict (
    State,
    state,
    runState,
    evalState,
    execState,
    mapState,
    withState,
    StateT(..),
    evalStateT,
    execStateT,
    mapStateT,
    withStateT,
    get,
    put,
    modify,
    modify',
    modifyM,
    gets,
    liftCallCC,
    liftCallCC',
    liftCatch,
    liftListen,
    liftPass,

  ) where

import Control.Monad.IO.Class
import Control.Monad.Signatures
import Control.Monad.Trans.Class

import Data.Functor.Contravariant

import Data.Functor.Identity

import Control.Applicative
import Control.Monad

import qualified Control.Monad.Fail as Fail

type State s = StateT s Identity

state :: (Monad m)
      => (s -> (a, s))
      -> StateT s m a
state f = StateT (return . f)
{-# INLINE state #-}

runState :: State s a
         -> s
         -> (a, s)
runState m = runIdentity . runStateT m
{-# INLINE runState #-}

evalState :: State s a
          -> s
          -> a
evalState m s = fst (runState m s)
{-# INLINE evalState #-}

execState :: State s a
          -> s
          -> s
execState m s = snd (runState m s)
{-# INLINE execState #-}

mapState :: ((a, s) -> (b, s)) -> State s a -> State s b
mapState f = mapStateT (Identity . f . runIdentity)
{-# INLINE mapState #-}

withState :: (s -> s) -> State s a -> State s a
withState = withStateT
{-# INLINE withState #-}

newtype StateT s m a = StateT { runStateT :: s -> m (a,s) }

evalStateT :: (Monad m) => StateT s m a -> s -> m a
evalStateT m s = do
    (a, _) <- runStateT m s
    return a
{-# INLINE evalStateT #-}

execStateT :: (Monad m) => StateT s m a -> s -> m s
execStateT m s = do
    (_, s') <- runStateT m s
    return s'
{-# INLINE execStateT #-}

mapStateT :: (m (a, s) -> n (b, s)) -> StateT s m a -> StateT s n b
mapStateT f m = StateT $ f . runStateT m
{-# INLINE mapStateT #-}

withStateT :: (s -> s) -> StateT s m a -> StateT s m a
withStateT f m = StateT $ runStateT m . f
{-# INLINE withStateT #-}

instance (Functor m) => Functor (StateT s m) where
    {-# SPECIALIZE instance Functor (StateT s Identity) #-}
    fmap f m = StateT $ \ s ->
        fmap (\ (a, s') -> (f a, s')) $ runStateT m s
    {-# INLINE fmap #-}

instance (Functor m, Monad m) => Applicative (StateT s m) where
    {-# SPECIALIZE instance Applicative (StateT s Identity) #-}
    pure a = StateT $ \ s -> return (a, s)
    {-# INLINE pure #-}
    StateT mf <*> StateT mx = StateT $ \ s -> do
        (f, s') <- mf s
        (x, s'') <- mx s'
        return (f x, s'')
    {-# INLINE (<*>) #-}
    m *> k = m >>= \_ -> k
    {-# INLINE (*>) #-}

instance (Functor m, MonadPlus m) => Alternative (StateT s m) where
    empty = StateT $ \ _ -> mzero
    {-# INLINE empty #-}
    StateT m <|> StateT n = StateT $ \ s -> m s `mplus` n s
    {-# INLINE (<|>) #-}

instance (Monad m) => Monad (StateT s m) where
    {-# SPECIALIZE instance Monad (StateT s Identity) #-}

    m >>= k  = StateT $ \ s -> do
        (a, s') <- runStateT m s
        runStateT (k a) s'
    {-# INLINE (>>=) #-}

instance (Fail.MonadFail m) => Fail.MonadFail (StateT s m) where
    fail str = StateT $ \ _ -> Fail.fail str
    {-# INLINE fail #-}

instance (MonadPlus m) => MonadPlus (StateT s m) where
    mzero       = StateT $ \ _ -> mzero
    {-# INLINE mzero #-}
    StateT m `mplus` StateT n = StateT $ \ s -> m s `mplus` n s
    {-# INLINE mplus #-}

instance MonadTrans (StateT s) where
    lift m = StateT $ \ s -> do
        a <- m
        return (a, s)
    {-# INLINE lift #-}

instance (MonadIO m) => MonadIO (StateT s m) where
    liftIO = lift . liftIO
    {-# INLINE liftIO #-}

instance Contravariant m => Contravariant (StateT s m) where
    contramap f m = StateT $ \s ->
      contramap (\ (a, s') -> (f a, s')) $ runStateT m s
    {-# INLINE contramap #-}

get :: (Monad m) => StateT s m s
get = state $ \ s -> (s, s)
{-# INLINE get #-}
{-# SPECIALIZE get :: StateT s Identity s #-}

put :: (Monad m) => s -> StateT s m ()
put s = state $ \ _ -> ((), s)
{-# INLINE put #-}
{-# SPECIALIZE put :: s -> StateT s Identity () #-}

modify :: (Monad m) => (s -> s) -> StateT s m ()
modify f = state $ \ s -> ((), f s)
{-# INLINE modify #-}
{-# SPECIALIZE modify :: (s -> s) -> StateT s Identity () #-}

modify' :: (Monad m) => (s -> s) -> StateT s m ()
modify' f = do
    s <- get
    put $! f s
{-# INLINE modify' #-}

modifyM :: (Monad m) => (s -> m s) -> StateT s m ()
modifyM f = StateT $ \ s -> do
    s' <- f s
    return ((), s')
{-# INLINE modifyM #-}

gets :: (Monad m) => (s -> a) -> StateT s m a
gets f = state $ \ s -> (f s, s)
{-# INLINE gets #-}
{-# SPECIALIZE gets :: (s -> a) -> StateT s Identity a #-}

liftCallCC :: CallCC m (a,s) (b,s) -> CallCC (StateT s m) a b
liftCallCC callCC f = StateT $ \ s ->
    callCC $ \ c ->
    runStateT (f (\ a -> StateT $ \ _ -> c (a, s))) s
{-# INLINE liftCallCC #-}

liftCallCC' :: CallCC m (a,s) (b,s) -> CallCC (StateT s m) a b
liftCallCC' callCC f = StateT $ \ s ->
    callCC $ \ c ->
    runStateT (f (\ a -> StateT $ \ s' -> c (a, s'))) s
{-# INLINE liftCallCC' #-}

liftCatch :: Catch e m (a,s) -> Catch e (StateT s m) a
liftCatch catchE m h =
    StateT $ \ s -> runStateT m s `catchE` \ e -> runStateT (h e) s
{-# INLINE liftCatch #-}

liftListen :: (Monad m) => Listen w m (a,s) -> Listen w (StateT s m) a
liftListen listen m = StateT $ \ s -> do
    ((a, s'), w) <- listen (runStateT m s)
    return ((a, w), s')
{-# INLINE liftListen #-}

liftPass :: (Monad m) => Pass w m (a,s) -> Pass w (StateT s m) a
liftPass pass m = StateT $ \ s -> pass $ do
    ((a, f), s') <- runStateT m s
    return ((a, s'), f)
{-# INLINE liftPass #-}

{-# MIMOID_SPECIALIZE state :: (s -> (a, s)) -> StateT s Identity a = stateIdentity #-}
{-# MIMOID_SPECIALIZE pure :: a -> StateT s Identity a = pureIdentity #-}
{-# MIMOID_SPECIALIZE (>>=) :: StateT s Identity a -> (a -> StateT s Identity b) -> StateT s Identity b = bindIdentity #-}
{-# MIMOID_SPECIALIZE (>>) :: StateT s Identity a -> StateT s Identity b -> StateT s Identity b = thenIdentity #-}
{-# MIMOID_SPECIALIZE (*>) :: StateT s Identity a -> StateT s Identity b -> StateT s Identity b = thenIdentity #-}
{-# MIMOID_SPECIALIZE modify' :: (s -> s) -> StateT s Identity () = modifyIdentity' #-}

stateIdentity :: (s -> (a, s)) -> StateT s Identity a
stateIdentity f = StateT (\s -> Identity (f s))

pureIdentity :: a -> StateT s Identity a
pureIdentity a = StateT (\s -> Identity (a, s))

bindIdentity :: StateT s Identity a -> (a -> StateT s Identity b) -> StateT s Identity b
bindIdentity (StateT m) k =
    StateT (\s -> case m s of Identity (a, s') -> runStateT (k a) s')

thenIdentity :: StateT s Identity a -> StateT s Identity b -> StateT s Identity b
thenIdentity (StateT m) (StateT k) =
    StateT (\s -> case m s of Identity (_, s') -> k s')

modifyIdentity' :: (s -> s) -> StateT s Identity ()
modifyIdentity' f = StateT (\s -> let s' = f s in s' `seq` Identity ((), s'))
