-- GHC.Generics (ADR 0221), from ghc-internal 9.1003.0. Unboxed value types are unavailable.
module GHC.Generics
  ( V1
  , U1 (..)
  , Par1 (..)
  , Rec1 (..)
  , K1 (..)
  , M1 (..)
  , (:+:) (..)
  , (:*:) (..)
  , (:.:) (..)
  , Rec0
  , R
  , D1
  , C1
  , S1
  , D
  , C
  , S
  , Datatype (..)
  , Constructor (..)
  , Selector (..)
  , Fixity (..)
  , FixityI (..)
  , Associativity (..)
  , prec
  , SourceUnpackedness (..)
  , SourceStrictness (..)
  , DecidedStrictness (..)
  , Meta (..)
  , Generic (..)
  , Generic1 (..)
  , Generically (..)
  ) where

import Control.Applicative (Alternative (..), liftA2)
import Control.Monad (MonadPlus)
import Control.Monad.Fix (MonadFix (..))
import Control.Monad.Zip (MonadZip (..))
import Data.Bifoldable (Bifoldable (..))
import Data.Bifunctor (Bifunctor (..))
import Data.Bitraversable (Bitraversable (..))
import Data.Foldable1 (Foldable1 (..))
import Data.Functor.Contravariant (Contravariant (..))
import Data.Ix (Ix)
import Data.Kind (Type)
import Data.Proxy (Proxy (..))
import GHC.TypeLits (KnownNat, KnownSymbol, Nat, Symbol, natVal, symbolVal)

-- The representations ---------------------------------------------------------------------

data V1 p
  deriving (Eq, Ord, Show, Functor, Foldable, Traversable)

data U1 p = U1

newtype Par1 p = Par1 { unPar1 :: p }
  deriving (Eq, Ord, Show, Functor, Foldable, Traversable)

newtype Rec1 f p = Rec1 { unRec1 :: f p }
  deriving (Eq, Ord, Show, Functor, Foldable, Traversable)

newtype K1 i c p = K1 { unK1 :: c }
  deriving (Eq, Ord, Show, Functor, Foldable, Traversable)

newtype M1 i c f p = M1 { unM1 :: f p }
  deriving (Eq, Ord, Show, Functor, Foldable, Traversable)

infixr 5 :+:
data (:+:) f g p = L1 (f p) | R1 (g p)
  deriving (Eq, Ord, Show, Functor, Foldable, Traversable)

infixr 6 :*:
data (:*:) f g p = f p :*: g p
  deriving (Eq, Ord, Show, Functor, Foldable, Traversable)

infixr 7 :.:
newtype (:.:) f g p = Comp1 { unComp1 :: f (g p) }
  deriving (Eq, Ord, Show, Functor, Foldable, Traversable)

type Rec0 = K1 R
type D1 = M1 D
type C1 = M1 C
type S1 = M1 S

data R
data D
data C
data S

instance Semigroup (V1 p) where
  v <> _ = v

instance Eq (U1 p) where
  _ == _ = True

instance Ord (U1 p) where
  compare _ _ = EQ

instance Show (U1 p) where
  showsPrec _ _ = showString "U1"

instance Functor U1 where
  fmap _ _ = U1

instance Foldable U1 where
  foldMap _ _ = mempty
  foldr _ z _ = z
  null _ = True
  length _ = 0

instance Traversable U1 where
  traverse _ _ = pure U1

instance Applicative U1 where
  pure _ = U1
  _ <*> _ = U1
  liftA2 _ _ _ = U1

instance Alternative U1 where
  empty = U1
  _ <|> _ = U1

instance Monad U1 where
  _ >>= _ = U1

instance MonadPlus U1

instance MonadZip U1 where
  mzipWith _ _ _ = U1

instance Semigroup (U1 p) where
  _ <> _ = U1

instance Monoid (U1 p) where
  mempty = U1

instance Applicative Par1 where
  pure = Par1
  Par1 f <*> Par1 x = Par1 (f x)
  liftA2 f (Par1 x) (Par1 y) = Par1 (f x y)

instance Monad Par1 where
  Par1 x >>= f = f x

instance MonadFix Par1 where
  mfix f = Par1 (let x = unPar1 (f x) in x)

instance MonadZip Par1 where
  mzipWith = liftA2

deriving instance Semigroup p => Semigroup (Par1 p)
deriving instance Monoid p => Monoid (Par1 p)

deriving instance Applicative f => Applicative (Rec1 f)
deriving instance Alternative f => Alternative (Rec1 f)
deriving instance MonadPlus f => MonadPlus (Rec1 f)
deriving instance Semigroup (f p) => Semigroup (Rec1 f p)
deriving instance Monoid (f p) => Monoid (Rec1 f p)

instance Monad f => Monad (Rec1 f) where
  Rec1 x >>= f = Rec1 (x >>= \a -> unRec1 (f a))

instance MonadFix f => MonadFix (Rec1 f) where
  mfix f = Rec1 (mfix (unRec1 . f))

instance MonadZip f => MonadZip (Rec1 f) where
  mzipWith f (Rec1 a) (Rec1 b) = Rec1 (mzipWith f a b)

instance Monoid c => Applicative (K1 i c) where
  pure _ = K1 mempty
  liftA2 _ (K1 a) (K1 b) = K1 (mappend a b)
  K1 a <*> K1 b = K1 (mappend a b)

deriving instance Semigroup c => Semigroup (K1 i c p)
deriving instance Monoid c => Monoid (K1 i c p)

deriving instance Applicative f => Applicative (M1 i c f)
deriving instance Alternative f => Alternative (M1 i c f)
deriving instance Monad f => Monad (M1 i c f)
deriving instance MonadPlus f => MonadPlus (M1 i c f)
deriving instance Semigroup (f p) => Semigroup (M1 i c f p)
deriving instance Monoid (f p) => Monoid (M1 i c f p)

instance MonadFix f => MonadFix (M1 i c f) where
  mfix f = M1 (mfix (unM1 . f))

instance MonadZip f => MonadZip (M1 i c f) where
  mzipWith f (M1 a) (M1 b) = M1 (mzipWith f a b)

instance (Applicative f, Applicative g) => Applicative (f :*: g) where
  pure a = pure a :*: pure a
  (f :*: g) <*> (x :*: y) = (f <*> x) :*: (g <*> y)
  liftA2 f (a :*: b) (x :*: y) = liftA2 f a x :*: liftA2 f b y

instance (Alternative f, Alternative g) => Alternative (f :*: g) where
  empty = empty :*: empty
  (x1 :*: y1) <|> (x2 :*: y2) = (x1 <|> x2) :*: (y1 <|> y2)

instance (Monad f, Monad g) => Monad (f :*: g) where
  (m :*: n) >>= f = (m >>= \a -> first' (f a)) :*: (n >>= \a -> second' (f a))

instance (MonadPlus f, MonadPlus g) => MonadPlus (f :*: g)

instance (MonadFix f, MonadFix g) => MonadFix (f :*: g) where
  mfix f = mfix (first' . f) :*: mfix (second' . f)

instance (MonadZip f, MonadZip g) => MonadZip (f :*: g) where
  mzipWith f (x1 :*: y1) (x2 :*: y2) = mzipWith f x1 x2 :*: mzipWith f y1 y2

instance (Semigroup (f p), Semigroup (g p)) => Semigroup ((f :*: g) p) where
  (x1 :*: y1) <> (x2 :*: y2) = (x1 <> x2) :*: (y1 <> y2)

instance (Monoid (f p), Monoid (g p)) => Monoid ((f :*: g) p) where
  mempty = mempty :*: mempty

first' :: (f :*: g) p -> f p
first' (a :*: _) = a

second' :: (f :*: g) p -> g p
second' (_ :*: b) = b

instance (Applicative f, Applicative g) => Applicative (f :.: g) where
  pure x = Comp1 (pure (pure x))
  Comp1 f <*> Comp1 x = Comp1 (liftA2 (<*>) f x)
  liftA2 f (Comp1 x) (Comp1 y) = Comp1 (liftA2 (liftA2 f) x y)

instance (Alternative f, Applicative g) => Alternative (f :.: g) where
  empty = Comp1 empty
  Comp1 a <|> Comp1 b = Comp1 (a <|> b)

deriving instance Semigroup (f (g p)) => Semigroup ((f :.: g) p)
deriving instance Monoid (f (g p)) => Monoid ((f :.: g) p)

-- The instances of classes that are not in the Prelude --------------------------------------

instance Contravariant V1 where
  contramap _ x = case x of {}

instance Contravariant U1 where
  contramap _ _ = U1

instance Contravariant (K1 i c) where
  contramap _ (K1 c) = K1 c

instance Contravariant f => Contravariant (Rec1 f) where
  contramap f (Rec1 a) = Rec1 (contramap f a)

instance Contravariant f => Contravariant (M1 i c f) where
  contramap f (M1 a) = M1 (contramap f a)

instance (Contravariant f, Contravariant g) => Contravariant (f :*: g) where
  contramap f (a :*: b) = contramap f a :*: contramap f b

instance (Contravariant f, Contravariant g) => Contravariant (f :+: g) where
  contramap f (L1 a) = L1 (contramap f a)
  contramap f (R1 a) = R1 (contramap f a)

instance (Functor f, Contravariant g) => Contravariant (f :.: g) where
  contramap f (Comp1 a) = Comp1 (fmap (contramap f) a)

instance Bifunctor (K1 i) where
  bimap f _ (K1 c) = K1 (f c)

instance Bifoldable (K1 i) where
  bifoldMap f _ (K1 c) = f c

instance Bitraversable (K1 i) where
  bitraverse f _ (K1 c) = K1 <$> f c

instance Foldable1 V1 where
  foldMap1 _ x = case x of {}

instance Foldable1 Par1 where
  foldMap1 f (Par1 a) = f a

deriving instance Foldable1 f => Foldable1 (Rec1 f)
deriving instance Foldable1 f => Foldable1 (M1 i c f)

instance (Foldable1 f, Foldable1 g) => Foldable1 (f :+: g) where
  foldMap1 f (L1 x) = foldMap1 f x
  foldMap1 f (R1 y) = foldMap1 f y

instance (Foldable1 f, Foldable1 g) => Foldable1 (f :*: g) where
  foldMap1 f (x :*: y) = foldMap1 f x <> foldMap1 f y

instance (Foldable1 f, Foldable1 g) => Foldable1 (f :.: g) where
  foldMap1 f (Comp1 x) = foldMap1 (foldMap1 f) x

-- The names in a type -----------------------------------------------------------------------

data Meta
  = MetaData Symbol Symbol Symbol Bool
  | MetaCons Symbol FixityI Bool
  | MetaSel (Maybe Symbol) SourceUnpackedness SourceStrictness DecidedStrictness

data Fixity = Prefix | Infix Associativity Int
  deriving (Eq, Show, Ord)

data FixityI = PrefixI | InfixI Associativity Nat

data Associativity = LeftAssociative | RightAssociative | NotAssociative
  deriving (Eq, Show, Ord, Enum, Bounded, Ix)

data SourceUnpackedness = NoSourceUnpackedness | SourceNoUnpack | SourceUnpack
  deriving (Eq, Show, Ord, Enum, Bounded, Ix)

data SourceStrictness = NoSourceStrictness | SourceLazy | SourceStrict
  deriving (Eq, Show, Ord, Enum, Bounded, Ix)

data DecidedStrictness = DecidedLazy | DecidedStrict | DecidedUnpack
  deriving (Eq, Show, Ord, Enum, Bounded, Ix)

prec :: Fixity -> Int
prec Prefix = 10
prec (Infix _ n) = n

class Datatype d where
  datatypeName :: t d f a -> [Char]
  moduleName :: t d f a -> [Char]
  packageName :: t d f a -> [Char]
  isNewtype :: t d f a -> Bool
  isNewtype _ = False

class Constructor c where
  conName :: t c f a -> [Char]
  conFixity :: t c f a -> Fixity
  conFixity _ = Prefix
  conIsRecord :: t c f a -> Bool
  conIsRecord _ = False

class Selector s where
  selName :: t s f a -> [Char]
  selSourceUnpackedness :: t s f a -> SourceUnpackedness
  selSourceStrictness :: t s f a -> SourceStrictness
  selDecidedStrictness :: t s f a -> DecidedStrictness

instance (KnownSymbol n, KnownSymbol m, KnownSymbol p, KnownBool nt)
    => Datatype ('MetaData n m p nt) where
  datatypeName _ = symbolVal (Proxy :: Proxy n)
  moduleName _ = symbolVal (Proxy :: Proxy m)
  packageName _ = symbolVal (Proxy :: Proxy p)
  isNewtype _ = boolVal (Proxy :: Proxy nt)

instance (KnownSymbol n, KnownFixity f, KnownBool r) => Constructor ('MetaCons n f r) where
  conName _ = symbolVal (Proxy :: Proxy n)
  conFixity _ = fixityVal (Proxy :: Proxy f)
  conIsRecord _ = boolVal (Proxy :: Proxy r)

instance (KnownName mn, KnownUnpackedness su, KnownStrictness ss, KnownDecision ds)
    => Selector ('MetaSel mn su ss ds) where
  selName _ = nameVal (Proxy :: Proxy mn)
  selSourceUnpackedness _ = unpackednessVal (Proxy :: Proxy su)
  selSourceStrictness _ = strictnessVal (Proxy :: Proxy ss)
  selDecidedStrictness _ = decisionVal (Proxy :: Proxy ds)

-- GHC has one class for all kinds here, `SingI`.

class KnownBool b where
  boolVal :: Proxy b -> Bool

instance KnownBool 'False where
  boolVal _ = False

instance KnownBool 'True where
  boolVal _ = True

class KnownAssociativity b where
  associativityVal :: Proxy b -> Associativity

instance KnownAssociativity 'LeftAssociative where
  associativityVal _ = LeftAssociative

instance KnownAssociativity 'RightAssociative where
  associativityVal _ = RightAssociative

instance KnownAssociativity 'NotAssociative where
  associativityVal _ = NotAssociative

class KnownFixity f where
  fixityVal :: Proxy f -> Fixity

instance KnownFixity 'PrefixI where
  fixityVal _ = Prefix

instance (KnownAssociativity a, KnownNat n) => KnownFixity ('InfixI a n) where
  fixityVal _ = Infix (associativityVal (Proxy :: Proxy a)) (fromIntegral (natVal (Proxy :: Proxy n)))

class KnownName n where
  nameVal :: Proxy n -> String

instance KnownName 'Nothing where
  nameVal _ = ""

instance KnownSymbol n => KnownName ('Just n) where
  nameVal _ = symbolVal (Proxy :: Proxy n)

class KnownUnpackedness b where
  unpackednessVal :: Proxy b -> SourceUnpackedness

instance KnownUnpackedness 'NoSourceUnpackedness where
  unpackednessVal _ = NoSourceUnpackedness

instance KnownUnpackedness 'SourceNoUnpack where
  unpackednessVal _ = SourceNoUnpack

instance KnownUnpackedness 'SourceUnpack where
  unpackednessVal _ = SourceUnpack

class KnownStrictness b where
  strictnessVal :: Proxy b -> SourceStrictness

instance KnownStrictness 'NoSourceStrictness where
  strictnessVal _ = NoSourceStrictness

instance KnownStrictness 'SourceLazy where
  strictnessVal _ = SourceLazy

instance KnownStrictness 'SourceStrict where
  strictnessVal _ = SourceStrict

class KnownDecision b where
  decisionVal :: Proxy b -> DecidedStrictness

instance KnownDecision 'DecidedLazy where
  decisionVal _ = DecidedLazy

instance KnownDecision 'DecidedStrict where
  decisionVal _ = DecidedStrict

instance KnownDecision 'DecidedUnpack where
  decisionVal _ = DecidedUnpack

-- The class --------------------------------------------------------------------------------

class Generic a where
  type Rep a :: Type -> Type
  from :: a -> Rep a x
  to :: Rep a x -> a

class Generic1 (f :: Type -> Type) where
  type Rep1 f :: Type -> Type
  from1 :: f a -> Rep1 f a
  to1 :: Rep1 f a -> f a

newtype Generically a = Generically a

instance (Generic a, Semigroup (Rep a ())) => Semigroup (Generically a) where
  Generically a <> Generically b = Generically (to (from a <> from b :: Rep a ()))

instance (Generic a, Monoid (Rep a ())) => Monoid (Generically a) where
  mempty = Generically (to (mempty :: Rep a ()))

-- The types of the base library ---------------------------------------------------------------

instance Generic (Maybe a) where
  type Rep (Maybe a) =
    D1 ('MetaData "Maybe" "GHC.Internal.Maybe" "main" 'False) ((C1 ('MetaCons "Nothing" 'PrefixI 'False) U1 :+: C1 ('MetaCons "Just" 'PrefixI 'False) (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 a))))
  from Nothing = M1 (L1 (M1 (U1)))
  from (Just x0) = M1 (R1 (M1 (M1 (K1 x0))))
  to (M1 (L1 (M1 (U1)))) = Nothing
  to (M1 (R1 (M1 (M1 (K1 x0))))) = (Just x0)

instance Generic (Either a b) where
  type Rep (Either a b) =
    D1 ('MetaData "Either" "GHC.Internal.Data.Either" "main" 'False) ((C1 ('MetaCons "Left" 'PrefixI 'False) (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 a)) :+: C1 ('MetaCons "Right" 'PrefixI 'False) (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 b))))
  from (Left x0) = M1 (L1 (M1 (M1 (K1 x0))))
  from (Right x0) = M1 (R1 (M1 (M1 (K1 x0))))
  to (M1 (L1 (M1 (M1 (K1 x0))))) = (Left x0)
  to (M1 (R1 (M1 (M1 (K1 x0))))) = (Right x0)

instance Generic Bool where
  type Rep Bool =
    D1 ('MetaData "Bool" "GHC.Types" "main" 'False) ((C1 ('MetaCons "False" 'PrefixI 'False) U1 :+: C1 ('MetaCons "True" 'PrefixI 'False) U1))
  from False = M1 (L1 (M1 (U1)))
  from True = M1 (R1 (M1 (U1)))
  to (M1 (L1 (M1 (U1)))) = False
  to (M1 (R1 (M1 (U1)))) = True

instance Generic Ordering where
  type Rep Ordering =
    D1 ('MetaData "Ordering" "GHC.Types" "main" 'False) ((C1 ('MetaCons "LT" 'PrefixI 'False) U1 :+: (C1 ('MetaCons "EQ" 'PrefixI 'False) U1 :+: C1 ('MetaCons "GT" 'PrefixI 'False) U1)))
  from LT = M1 (L1 (M1 (U1)))
  from EQ = M1 (R1 (L1 (M1 (U1))))
  from GT = M1 (R1 (R1 (M1 (U1))))
  to (M1 (L1 (M1 (U1)))) = LT
  to (M1 (R1 (L1 (M1 (U1))))) = EQ
  to (M1 (R1 (R1 (M1 (U1))))) = GT

instance Generic [a] where
  type Rep [a] =
    D1 ('MetaData "List" "GHC.Types" "main" 'False) ((C1 ('MetaCons "[]" 'PrefixI 'False) U1 :+: C1 ('MetaCons ":" ('InfixI 'RightAssociative 5) 'False) ((S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 a) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 [a])))))
  from [] = M1 (L1 (M1 (U1)))
  from (x0 : x1) = M1 (R1 (M1 ((M1 (K1 x0) :*: M1 (K1 x1)))))
  to (M1 (L1 (M1 (U1)))) = []
  to (M1 (R1 (M1 ((M1 (K1 x0) :*: M1 (K1 x1)))))) = (x0 : x1)

instance Generic () where
  type Rep () =
    D1 ('MetaData "Unit" "GHC.Tuple" "main" 'False) (C1 ('MetaCons "()" 'PrefixI 'False) U1)
  from () = M1 (M1 (U1))
  to (M1 (M1 (U1))) = ()

instance Generic (a, b) where
  type Rep (a, b) =
    D1 ('MetaData "Tuple2" "GHC.Tuple" "main" 'False) (C1 ('MetaCons "(,)" 'PrefixI 'False) ((S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 a) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 b))))
  from (x0, x1) = M1 (M1 ((M1 (K1 x0) :*: M1 (K1 x1))))
  to (M1 (M1 ((M1 (K1 x0) :*: M1 (K1 x1))))) = (x0, x1)

instance Generic (a, b, c) where
  type Rep (a, b, c) =
    D1 ('MetaData "Tuple3" "GHC.Tuple" "main" 'False) (C1 ('MetaCons "(,,)" 'PrefixI 'False) ((S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 a) :*: (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 b) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 c)))))
  from (x0, x1, x2) = M1 (M1 ((M1 (K1 x0) :*: (M1 (K1 x1) :*: M1 (K1 x2)))))
  to (M1 (M1 ((M1 (K1 x0) :*: (M1 (K1 x1) :*: M1 (K1 x2)))))) = (x0, x1, x2)

instance Generic (a, b, c, d) where
  type Rep (a, b, c, d) =
    D1 ('MetaData "Tuple4" "GHC.Tuple" "main" 'False) (C1 ('MetaCons "(,,,)" 'PrefixI 'False) (((S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 a) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 b)) :*: (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 c) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 d)))))
  from (x0, x1, x2, x3) = M1 (M1 (((M1 (K1 x0) :*: M1 (K1 x1)) :*: (M1 (K1 x2) :*: M1 (K1 x3)))))
  to (M1 (M1 (((M1 (K1 x0) :*: M1 (K1 x1)) :*: (M1 (K1 x2) :*: M1 (K1 x3)))))) = (x0, x1, x2, x3)

instance Generic (a, b, c, d, e) where
  type Rep (a, b, c, d, e) =
    D1 ('MetaData "Tuple5" "GHC.Tuple" "main" 'False) (C1 ('MetaCons "(,,,,)" 'PrefixI 'False) (((S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 a) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 b)) :*: (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 c) :*: (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 d) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 e))))))
  from (x0, x1, x2, x3, x4) = M1 (M1 (((M1 (K1 x0) :*: M1 (K1 x1)) :*: (M1 (K1 x2) :*: (M1 (K1 x3) :*: M1 (K1 x4))))))
  to (M1 (M1 (((M1 (K1 x0) :*: M1 (K1 x1)) :*: (M1 (K1 x2) :*: (M1 (K1 x3) :*: M1 (K1 x4))))))) = (x0, x1, x2, x3, x4)

instance Generic (a, b, c, d, e, f) where
  type Rep (a, b, c, d, e, f) =
    D1 ('MetaData "Tuple6" "GHC.Tuple" "main" 'False) (C1 ('MetaCons "(,,,,,)" 'PrefixI 'False) (((S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 a) :*: (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 b) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 c))) :*: (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 d) :*: (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 e) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 f))))))
  from (x0, x1, x2, x3, x4, x5) = M1 (M1 (((M1 (K1 x0) :*: (M1 (K1 x1) :*: M1 (K1 x2))) :*: (M1 (K1 x3) :*: (M1 (K1 x4) :*: M1 (K1 x5))))))
  to (M1 (M1 (((M1 (K1 x0) :*: (M1 (K1 x1) :*: M1 (K1 x2))) :*: (M1 (K1 x3) :*: (M1 (K1 x4) :*: M1 (K1 x5))))))) = (x0, x1, x2, x3, x4, x5)

instance Generic (a, b, c, d, e, f, g) where
  type Rep (a, b, c, d, e, f, g) =
    D1 ('MetaData "Tuple7" "GHC.Tuple" "main" 'False) (C1 ('MetaCons "(,,,,,,)" 'PrefixI 'False) (((S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 a) :*: (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 b) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 c))) :*: ((S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 d) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 e)) :*: (S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 f) :*: S1 ('MetaSel 'Nothing 'NoSourceUnpackedness 'NoSourceStrictness 'DecidedLazy) (Rec0 g))))))
  from (x0, x1, x2, x3, x4, x5, x6) = M1 (M1 (((M1 (K1 x0) :*: (M1 (K1 x1) :*: M1 (K1 x2))) :*: ((M1 (K1 x3) :*: M1 (K1 x4)) :*: (M1 (K1 x5) :*: M1 (K1 x6))))))
  to (M1 (M1 (((M1 (K1 x0) :*: (M1 (K1 x1) :*: M1 (K1 x2))) :*: ((M1 (K1 x3) :*: M1 (K1 x4)) :*: (M1 (K1 x5) :*: M1 (K1 x6))))))) = (x0, x1, x2, x3, x4, x5, x6)
