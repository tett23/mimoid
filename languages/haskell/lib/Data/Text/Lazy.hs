-- Lazy text (ADR 0049, ADR 0069): a strict text in a newtype.
module Data.Text.Lazy
  ( Text
  , toStrict
  , fromStrict
  , empty
  , null
  , length
  , cons
  , snoc
  , pack
  , unpack
  , append
  , concat
  ) where

import Prelude hiding (null, length, concat)
import qualified Prelude as P
import Data.Int (Int64)
import Data.String (IsString (..))
import qualified Data.Text as TS
import qualified Data.Text.Internal as TI

infixr 5 `cons`

newtype Text = Text TI.Text deriving (Eq, Ord)

instance Show Text where
  showsPrec d (Text t) = showsPrec d (TS.unpack t)

instance Semigroup Text where
  Text a <> Text b = Text (TI.concatTexts [a, b])

instance Monoid Text where
  mempty = empty

instance IsString Text where
  fromString s = pack s

toStrict :: Text -> TI.Text
toStrict (Text t) = t

fromStrict :: TI.Text -> Text
fromStrict t = Text t

empty :: Text
empty = Text TS.empty

null :: Text -> Bool
null (Text t) = TS.null t

length :: Text -> Int64
length (Text t) = fromIntegral (TS.length t)

pack :: String -> Text
pack s = Text (TS.pack s)

unpack :: Text -> String
unpack (Text t) = TS.unpack t

cons :: Char -> Text -> Text
cons c (Text t) = Text (TS.append (TS.singleton c) t)

snoc :: Text -> Char -> Text
snoc (Text t) c = Text (TS.append t (TS.singleton c))

append :: Text -> Text -> Text
append (Text a) (Text b) = Text (TS.append a b)

concat :: [Text] -> Text
concat xs = Text (TS.concat (P.map toStrict xs))
