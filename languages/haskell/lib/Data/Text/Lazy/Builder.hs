-- Builders of text (ADR 0049): a difference list of strict texts.
module Data.Text.Lazy.Builder (Builder, fromText, fromString, singleton, toLazyText) where

import Data.String (IsString)
import qualified Data.Text as T
import qualified Data.Text.Internal as TI
import qualified Data.Text.Lazy as L

newtype Builder = Builder ([T.Text] -> [T.Text])

instance Semigroup Builder where
  Builder f <> Builder g = Builder (\rest -> f (g rest))

instance Monoid Builder where
  mempty = Builder (\rest -> rest)

instance IsString Builder where
  fromString s = fromText (T.pack s)

fromText :: T.Text -> Builder
fromText t = Builder (\rest -> t : rest)

fromString :: String -> Builder
fromString s = fromText (T.pack s)

singleton :: Char -> Builder
singleton c = fromText (T.pack [c])

toLazyText :: Builder -> L.Text
toLazyText (Builder f) = L.fromStrict (TI.concatTexts (f []))
