-- Made from Control/Monad/Signatures.hs of transformers 0.6.1.1 by
-- scripts/import-transformers.sh and scripts/transformers.patch (ADR 0201). Do not edit.
--
-- Copyright   :  (c) Ross Paterson 2012
-- License     :  BSD-style (see NOTICE)

module Control.Monad.Signatures (
    CallCC, Catch, Listen, Pass
  ) where

type CallCC m a b = ((a -> m b) -> m a) -> m a

type Catch e m a = m a -> (e -> m a) -> m a

type Listen w m a = m a -> m (a, w)

type Pass w m a =  m (a, w -> w) -> m a
