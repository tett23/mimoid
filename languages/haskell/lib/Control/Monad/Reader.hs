-- Made from Control/Monad/Reader.hs of mtl 2.3.1 by
-- scripts/import-mtl.sh and scripts/mtl.patch (ADR 0211). Do not edit.
--
{-# LANGUAGE Safe #-}

module Control.Monad.Reader (
    MonadReader.MonadReader(..),
    MonadReader.asks,
    Reader,
    runReader,
    mapReader,
    withReader,
    ReaderT(ReaderT),
    runReaderT,
    mapReaderT,
    withReaderT,
    module Control.Monad.Trans,

    ) where

import qualified Control.Monad.Reader.Class as MonadReader
import Control.Monad.Trans

import Control.Monad.Trans.Reader (
    Reader, runReader, mapReader, withReader,
    ReaderT(ReaderT), runReaderT, mapReaderT, withReaderT)
