-- The instances of Read for the type of Data.Graph (ADR 0199), from containers 0.7.
module GHC.Internal.Read.Graph () where

import Data.Functor.Classes (Read1 (..), readsData, readsUnaryWith)
import Data.Graph (SCC (..))
import GHC.Internal.Read
import Prelude

deriving instance Read a => Read (SCC a)

instance Read1 SCC where
  liftReadsPrec rp rl = readsData $
    readsUnaryWith rp "AcyclicSCC" AcyclicSCC <>
    readsUnaryWith (liftReadsPrec rp rl) "NECyclicSCC" NECyclicSCC <>
    readsUnaryWith (const rl) "CyclicSCC" CyclicSCC
