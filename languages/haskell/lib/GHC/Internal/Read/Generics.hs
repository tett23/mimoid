-- The instances of Read for GHC.Generics (ADR 0221).
module GHC.Internal.Read.Generics () where

import GHC.Generics
import GHC.Internal.Read (Read)

deriving instance Read (V1 p)
deriving instance Read (U1 p)
deriving instance Read p => Read (Par1 p)
deriving instance Read (f p) => Read (Rec1 f p)
deriving instance Read c => Read (K1 i c p)
deriving instance Read (f p) => Read (M1 i c f p)
deriving instance (Read (f p), Read (g p)) => Read ((f :+: g) p)
deriving instance (Read (f p), Read (g p)) => Read ((f :*: g) p)
deriving instance Read (f (g p)) => Read ((f :.: g) p)
deriving instance Read Fixity
deriving instance Read Associativity
deriving instance Read SourceUnpackedness
deriving instance Read SourceStrictness
deriving instance Read DecidedStrictness
