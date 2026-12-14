-- Lazy text (ADR 0049): a strict text in a newtype.
module Data.Text.Lazy (Text, toStrict, fromStrict) where

import qualified Data.Text.Internal as T

newtype Text = Text T.Text

toStrict :: Text -> T.Text
toStrict (Text t) = t

fromStrict :: T.Text -> Text
fromStrict t = Text t
