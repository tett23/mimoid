-- Text.ParserCombinators.ReadPrec (ADR 0197), from ghc-internal 9.1003.0.
-- The type and the conversions to and from ReadS are in the Prelude.
module Text.ParserCombinators.ReadPrec
  (
  ReadPrec,
  Prec,
  minPrec,
  lift,
  prec,
  step,
  reset,
  get,
  look,
  (+++),
  (<++),
  pfail,
  choice,
  readPrec_to_P,
  readP_to_Prec,
  readPrec_to_S,
  readS_to_Prec
  ) where

import GHC.Internal.Base (Alternative (empty, (<|>)), MonadPlus)
import Prelude
import Text.ParserCombinators.ReadP (ReadP)
import qualified Text.ParserCombinators.ReadP as ReadP

instance Functor ReadPrec where
  fmap h (Prim'Prec f) = Prim'Prec (\n -> fmap h (f n))

instance Applicative ReadPrec where
    pure x  = Prim'Prec (\_ -> pure x)
    mf <*> mx = mf >>= \f -> mx >>= \x -> return (f x)

instance Monad ReadPrec where
  Prim'Prec f >>= k = Prim'Prec (\n -> do a <- f n; case k a of Prim'Prec f' -> f' n)

instance MonadFail ReadPrec where
  fail s    = Prim'Prec (\_ -> fail s)

instance MonadPlus ReadPrec

instance Alternative ReadPrec where
  empty = pfail
  (<|>) = (+++)

type Prec = Int

minPrec :: Prec
minPrec = 0

lift :: ReadP a -> ReadPrec a
lift m = Prim'Prec (\_ -> m)

step :: ReadPrec a -> ReadPrec a
step (Prim'Prec f) = Prim'Prec (\n -> f (n+1))

reset :: ReadPrec a -> ReadPrec a
reset (Prim'Prec f) = Prim'Prec (\_ -> f minPrec)

prec :: Prec -> ReadPrec a -> ReadPrec a
prec n (Prim'Prec f) = Prim'Prec (\c -> if c <= n then f n else ReadP.pfail)

get :: ReadPrec Char
get = lift ReadP.get

look :: ReadPrec String
look = lift ReadP.look

(+++) :: ReadPrec a -> ReadPrec a -> ReadPrec a
Prim'Prec f1 +++ Prim'Prec f2 = Prim'Prec (\n -> f1 n ReadP.+++ f2 n)

(<++) :: ReadPrec a -> ReadPrec a -> ReadPrec a
Prim'Prec f1 <++ Prim'Prec f2 = Prim'Prec (\n -> f1 n ReadP.<++ f2 n)

pfail :: ReadPrec a
pfail = lift ReadP.pfail

choice :: [ReadPrec a] -> ReadPrec a
choice ps = foldr (+++) pfail ps

readPrec_to_P :: ReadPrec a -> (Int -> ReadP a)
readPrec_to_P (Prim'Prec f) = f

readP_to_Prec :: (Int -> ReadP a) -> ReadPrec a
readP_to_Prec f = Prim'Prec f
