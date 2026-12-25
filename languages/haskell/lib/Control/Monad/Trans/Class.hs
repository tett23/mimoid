-- Made from Control/Monad/Trans/Class.hs of transformers 0.6.1.1 by
-- scripts/import-transformers.sh and scripts/transformers.patch (ADR 0201). Do not edit.
--
-- Copyright   :  (c) Andy Gill 2001,
--                (c) Oregon Graduate Institute of Science and Technology, 2001
-- License     :  BSD-style (see NOTICE)

module Control.Monad.Trans.Class (
    MonadTrans(..)

  ) where

class MonadTrans t where

    lift :: (Monad m) => m a -> t m a
