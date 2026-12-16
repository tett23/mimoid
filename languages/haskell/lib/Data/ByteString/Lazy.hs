-- Lazy byte strings (ADR 0049): a strict byte string in a newtype.
module Data.ByteString.Lazy (ByteString, toStrict, fromStrict) where

import qualified Data.ByteString.Internal as S

newtype ByteString = ByteString S.ByteString

toStrict :: ByteString -> S.ByteString
toStrict (ByteString b) = b

fromStrict :: S.ByteString -> ByteString
fromStrict b = ByteString b
