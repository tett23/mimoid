-- Made from Control/Monad/Trans.hs of mtl 2.3.1 by
-- scripts/import-mtl.sh and scripts/mtl.patch (ADR 0211). Do not edit.
--
-- Copyright   :  (c) Andy Gill 2001,
--                (c) Oregon Graduate Institute of Science and Technology, 2001
-- License     :  BSD-style (see NOTICE)
{-# LANGUAGE Safe #-}

module Control.Monad.Trans (
    module Control.Monad.Trans.Class,
    module Control.Monad.IO.Class
  ) where

import Control.Monad.IO.Class
import Control.Monad.Trans.Class
