-- Lazy byte strings (ADR 0049, ADR 0132): a strict byte string in a newtype.
module Data.ByteString.Lazy (ByteString, toStrict, fromStrict, foldrChunks) where

import qualified Data.ByteString.Internal as S

newtype ByteString = ByteString S.ByteString

toStrict :: ByteString -> S.ByteString
toStrict (ByteString b) = b

fromStrict :: S.ByteString -> ByteString
fromStrict b = ByteString b

foldrChunks :: (S.ByteString -> a -> a) -> a -> ByteString -> a
foldrChunks f z (ByteString b) = if S.length b == 0 then z else f b z
