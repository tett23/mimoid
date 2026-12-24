-- The strict state monad (ADR 0049).
module Control.Monad.State.Strict
  ( MonadIO (..)
  , State
  , runState
  , evalState
  , execState
  , state
  , get
  , put
  , modify
  , modify'
  , gets
  , mapM
  , mapM_
  , when
  ) where

import Control.Monad (when)
import Control.Monad.IO.Class (MonadIO (..))

newtype State s a = State (s -> (a, s))

runState :: State s a -> s -> (a, s)
runState (State f) s = f s

evalState :: State s a -> s -> a
evalState m s = fst (runState m s)

execState :: State s a -> s -> s
execState m s = snd (runState m s)

state :: (s -> (a, s)) -> State s a
state f = State f

instance Functor (State s) where
  fmap f (State g) = State (\s -> case g s of (a, s1) -> (f a, s1))

instance Applicative (State s) where
  pure a = State (\s -> (a, s))
  State f <*> State g = State (\s -> case f s of (h, s1) -> case g s1 of (a, s2) -> (h a, s2))
  State f *> State g = State (\s -> case f s of (_, s1) -> g s1)

instance Monad (State s) where
  State g >>= k = State (\s -> case g s of (a, s1) -> runState (k a) s1)

get :: State s s
get = State (\s -> (s, s))

put :: s -> State s ()
put s = State (\_ -> ((), s))

modify :: (s -> s) -> State s ()
modify f = State (\s -> ((), f s))

modify' :: (s -> s) -> State s ()
modify' f = State (\s -> let s1 = f s in prim'seq s1 ((), s1))

gets :: (s -> a) -> State s a
gets f = State (\s -> (f s, s))
