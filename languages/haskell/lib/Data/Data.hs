{-# LANGUAGE RankNTypes, FlexibleInstances #-}
-- Data reflection and traversal (ADR 0341).
module Data.Data
  ( Data (..), module Data.Typeable
  , DataType, DataRep (..), Constr, ConstrRep (..), ConIndex, Fixity (..)
  , mkDataType, mkIntType, mkCharType, mkFloatType, mkNoRepType
  , dataTypeName, dataTypeRep, dataTypeConstrs, indexConstr, maxConstrIndex
  , mkConstr, mkConstrTag, mkIntegralConstr, mkCharConstr, mkRealConstr
  , constrType, constrRep, constrFields, constrFixity, constrIndex, showConstr
  , fromConstr, fromConstrB, fromConstrM
  ) where

import Control.Monad (MonadPlus (..))
import Data.Typeable
import Data.Functor.Const (Const (..))
import Data.Functor.Identity (Identity (..))

data DataType = DataType String DataRep

data DataRep = AlgRep [Constr] | IntRep | FloatRep | CharRep | NoRep

type ConIndex = Int
data Fixity = Prefix | Infix deriving (Eq, Show)

data ConstrRep
  = AlgConstr ConIndex
  | IntConstr Integer
  | FloatConstr Rational
  | CharConstr Char
  deriving (Eq, Show)

data Constr = Constr DataType ConstrRep String [String] Fixity

instance Eq Constr where
  a == b = constrRep a == constrRep b

instance Show Constr where
  showsPrec _ c = showString (showConstr c)

class Typeable a => Data a where
  gfoldl :: (forall d b. Data d => c (d -> b) -> d -> c b)
         -> (forall g. g -> c g) -> a -> c a
  gfoldl _ z x = z x

  gunfold :: (forall b r. Data b => c (b -> r) -> c r)
          -> (forall r. r -> c r) -> Constr -> c a

  toConstr :: a -> Constr
  dataTypeOf :: a -> DataType

  dataCast1 :: Typeable t => (forall d. Data d => c (t d)) -> Maybe (c a)
  dataCast1 _ = Nothing

  dataCast2 :: Typeable t => (forall d e. (Data d, Data e) => c (t d e)) -> Maybe (c a)
  dataCast2 _ = Nothing

  gmapT :: (forall d. Data d => d -> d) -> a -> a
  gmapT f x = runIdentity (gfoldl (\(Identity k) d -> Identity (k (f d))) Identity x)

  gmapQl :: (r -> u -> r) -> r -> (forall d. Data d => d -> u) -> a -> r
  gmapQl combine initial f x =
    getConst (gfoldl (\(Const acc) d -> Const (combine acc (f d))) (\_ -> Const initial) x)

  gmapQr :: (u -> r -> r) -> r -> (forall d. Data d => d -> u) -> a -> r
  gmapQr combine initial f x =
    getConst (gfoldl (\(Const acc) d -> Const (acc . combine (f d))) (\_ -> Const id) x) initial

  gmapQ :: (forall d. Data d => d -> u) -> a -> [u]
  gmapQ f x = gmapQr (:) [] f x

  gmapQi :: Int -> (forall d. Data d => d -> u) -> a -> u
  gmapQi i f x = gmapQ f x !! i

  gmapM :: Monad m => (forall d. Data d => d -> m d) -> a -> m a
  gmapM f x = gfoldl (\k d -> k >>= \apply -> f d >>= \d' -> return (apply d')) return x

  gmapMp :: MonadPlus m => (forall d. Data d => d -> m d) -> a -> m a
  gmapMp f x = mapSuccessfulFields True f x

  gmapMo :: MonadPlus m => (forall d. Data d => d -> m d) -> a -> m a
  gmapMo f x = mapSuccessfulFields False f x

-- Each branch carries whether it has transformed a field. Lookup order follows gfoldl.
newtype FieldChoice m a = FieldChoice (m (a, Bool))

mapSuccessfulFields :: (Data a, MonadPlus m)
                    => Bool -> (forall d. Data d => d -> m d) -> a -> m a
mapSuccessfulFields allowMany f x =
  case gfoldl step (\g -> FieldChoice (return (g, False))) x of
    FieldChoice choices -> choices >>= \(y, changed) ->
      if changed then return y else mzero
  where
    step (FieldChoice partial) d = FieldChoice (partial >>= \(apply, changed) ->
      let unchanged = return (apply d, changed)
          transformed = f d >>= \d' -> return (apply d', True)
      in if allowMany || not changed then transformed `mplus` unchanged else unchanged)

fromConstr :: Data a => Constr -> a
fromConstr = fromConstrB (error "fromConstr: undefined field")

fromConstrB :: Data a => (forall d. Data d => d) -> Constr -> a
fromConstrB field c = runIdentity (gunfold (\(Identity f) -> Identity (f field)) Identity c)

fromConstrM :: (Monad m, Data a) => (forall d. Data d => m d) -> Constr -> m a
fromConstrM field c = gunfold (\k -> k >>= \f -> field >>= \d -> return (f d)) return c

mkDataType :: String -> [Constr] -> DataType
mkDataType name cs = DataType name (AlgRep cs)

mkIntType, mkCharType, mkFloatType, mkNoRepType :: String -> DataType
mkIntType name = DataType name IntRep
mkCharType name = DataType name CharRep
mkFloatType name = DataType name FloatRep
mkNoRepType name = DataType name NoRep

dataTypeName :: DataType -> String
dataTypeName (DataType name _) = name

dataTypeRep :: DataType -> DataRep
dataTypeRep (DataType _ rep) = rep

dataTypeConstrs :: DataType -> [Constr]
dataTypeConstrs ty = case dataTypeRep ty of
  AlgRep cs -> cs
  _ -> error "dataTypeConstrs is only defined for algebraic data types"

indexConstr :: DataType -> ConIndex -> Constr
indexConstr ty i = dataTypeConstrs ty !! (i - 1)

maxConstrIndex :: DataType -> ConIndex
maxConstrIndex ty = length (dataTypeConstrs ty)

mkConstr :: DataType -> String -> [String] -> Fixity -> Constr
mkConstr ty name fields fixity =
  let findIndex i cs = case cs of
        [] -> error "mkConstr: constructor absent from data type"
        c : rest -> if showConstr c == name then i else findIndex (i + 1) rest
  in mkConstrTag ty name (findIndex 1 (dataTypeConstrs ty)) fields fixity

mkConstrTag :: DataType -> String -> ConIndex -> [String] -> Fixity -> Constr
mkConstrTag ty name index fields fixity = Constr ty (AlgConstr index) name fields fixity

mkIntegralConstr :: (Integral a, Show a) => DataType -> a -> Constr
mkIntegralConstr ty n =
  Constr ty (IntConstr (toInteger n)) (show n) [] Prefix

mkCharConstr :: DataType -> Char -> Constr
mkCharConstr ty c = Constr ty (CharConstr c) (show c) [] Prefix

mkRealConstr :: (Real a, Show a) => DataType -> a -> Constr
mkRealConstr ty n =
  Constr ty (FloatConstr (toRational n)) (show n) [] Prefix

constrType :: Constr -> DataType
constrType (Constr ty _ _ _ _) = ty

constrRep :: Constr -> ConstrRep
constrRep (Constr _ rep _ _ _) = rep

constrFields :: Constr -> [String]
constrFields (Constr _ _ _ fields _) = fields

constrFixity :: Constr -> Fixity
constrFixity (Constr _ _ _ _ fixity) = fixity

constrIndex :: Constr -> ConIndex
constrIndex c = case constrRep c of
  AlgConstr i -> i
  _ -> error "constrIndex is only defined for algebraic data types"

showConstr :: Constr -> String
showConstr (Constr _ _ name _ _) = name

intType :: DataType
intType = mkIntType "Prelude.Int"

instance Data Int where
  gunfold _ z c = case constrRep c of
    IntConstr i -> z (fromInteger i :: Int)
    _ -> error "gunfold: Int constructor expected"
  toConstr = mkIntegralConstr intType
  dataTypeOf _ = intType

charType :: DataType
charType = mkCharType "Prelude.Char"

instance Data Char where
  gunfold _ z c = case constrRep c of
    CharConstr ch -> z ch
    _ -> error "gunfold: Char constructor expected"
  toConstr = mkCharConstr charType
  dataTypeOf _ = charType

listType :: DataType
listType = mkDataType "Prelude.[]" [nilConstr, consConstr]

nilConstr, consConstr :: Constr
nilConstr = mkConstrTag listType "[]" 1 [] Prefix
consConstr = mkConstrTag listType "(:)" 2 [] Infix

instance Data a => Data [a] where
  gfoldl k z xs = case xs of
    [] -> z []
    a : as -> k (k (z (:)) a) as
  gunfold k z c = case constrIndex c of
    1 -> z []
    2 -> k (k (z (:)))
    _ -> error "gunfold: invalid list constructor"
  toConstr xs = case xs of
    [] -> nilConstr
    _ : _ -> consConstr
  dataTypeOf _ = listType
