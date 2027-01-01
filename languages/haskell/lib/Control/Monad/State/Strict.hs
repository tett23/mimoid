-- Made from Control/Monad/State/Strict.hs of mtl 2.3.1 by
-- scripts/import-mtl.sh and scripts/mtl.patch (ADR 0211). Do not edit.
--
-- Copyright   :  (c) Andy Gill 2001,
--                (c) Oregon Graduate Institute of Science and Technology, 2001
-- License     :  BSD-style (see NOTICE)
{-# LANGUAGE Safe #-}

module Control.Monad.State.Strict (
    MonadState.MonadState(..),
    MonadState.modify,
    MonadState.modify',
    MonadState.gets,
    State,
    runState,
    evalState,
    execState,
    mapState,
    withState,
    StateT(StateT),
    runStateT,
    evalStateT,
    execStateT,
    mapStateT,
    withStateT,
    module Control.Monad.Trans,
  ) where

import qualified Control.Monad.State.Class as MonadState
import Control.Monad.Trans

import Control.Monad.Trans.State.Strict
        (State, runState, evalState, execState, mapState, withState,
         StateT(StateT), runStateT, evalStateT, execStateT, mapStateT, withStateT)
