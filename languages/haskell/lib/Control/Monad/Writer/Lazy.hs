-- Made from Control/Monad/Writer/Lazy.hs of mtl 2.3.1 by
-- scripts/import-mtl.sh and scripts/mtl.patch (ADR 0211). Do not edit.
--
-- Copyright   :  (c) Andy Gill 2001,
--                (c) Oregon Graduate Institute of Science and Technology, 2001
-- License     :  BSD-style (see NOTICE)
{-# LANGUAGE Safe #-}

module Control.Monad.Writer.Lazy (
    MonadWriter.MonadWriter(..),
    MonadWriter.listens,
    MonadWriter.censor,
    Writer,
    runWriter,
    execWriter,
    mapWriter,
    WriterT(WriterT),
    runWriterT,
    execWriterT,
    mapWriterT,
    module Control.Monad.Trans,
  ) where

import qualified Control.Monad.Writer.Class as MonadWriter
import Control.Monad.Trans
import Control.Monad.Trans.Writer.Lazy (
        Writer, runWriter, execWriter, mapWriter,
        WriterT(WriterT), runWriterT, execWriterT, mapWriterT)
