-- Converting lazy text to and from lazy byte strings (ADR 0198), as in text 2.1.3.
module Data.Text.Lazy.Encoding
  ( decodeLatin1
  , decodeUtf8'
  , decodeUtf8With
  , decodeUtf16LEWith
  , decodeUtf16BEWith
  , decodeUtf32LEWith
  , decodeUtf32BEWith
  , decodeASCII
  , decodeUtf8
  , decodeUtf16LE
  , decodeUtf16BE
  , decodeUtf32LE
  , decodeUtf32BE
  , encodeUtf8
  , encodeUtf16LE
  , encodeUtf16BE
  , encodeUtf32LE
  , encodeUtf32BE
  , encodeUtf8Builder
  ) where

import qualified Data.ByteString.Builder as BB
import qualified Data.ByteString.Internal as S
import qualified Data.ByteString.Lazy as B
import qualified Data.ByteString.Lazy.Internal as B
import qualified Data.Text.Encoding as TE
import Data.Text.Encoding.Error
import qualified Data.Text.Internal as T
import Data.Text.Internal.Lazy
import Data.Text.Lazy (pack)

decodeASCII, decodeLatin1 :: B.ByteString -> Text
decodeASCII = B.foldrChunks (\b rest -> chunk (TE.decodeASCII b) rest) empty
decodeLatin1 = B.foldrChunks (\b rest -> chunk (TE.decodeLatin1 b) rest) empty

decodeUtf8With :: OnDecodeError -> B.ByteString -> Text
decodeUtf8With onErr = go TE.startUtf8State
  where
    go s B.Empty = piece (TE.skipIncomplete onErr invalidUtf8 s) Empty
    go s (B.Chunk b bs) = case TE.decodeUtf8Pieces onErr invalidUtf8 s b of
      (t, s') -> piece t (go s' bs)
    piece t rest = if TE.builderLength t == 0 then rest else Chunk (TE.strictBuilderToText t) rest

invalidUtf8 :: String
invalidUtf8 = "Data.Text.Internal.Encoding: Invalid UTF-8 stream"

decodeUtf8 :: B.ByteString -> Text
decodeUtf8 = decodeUtf8With strictDecode

decodeUtf8' :: B.ByteString -> Either UnicodeException Text
decodeUtf8' bs0 = go TE.startUtf8State bs0
  where
    go s B.Empty = case TE.stateBytes s of
      [] -> Right (decodeUtf8 bs0)
      bs -> failed (last bs)
    go s (B.Chunk b bs) = case TE.validateUtf8More s b of
      (_, Just s') -> go s' bs
      (k, Nothing)
        | k < 0 -> failed (last (TE.stateBytes s))
        | otherwise -> failed (S.unsafeIndex b k)
    failed b = Left (DecodeError invalidUtf8 (Just (fromIntegral b)))

encodeUtf8 :: Text -> B.ByteString
encodeUtf8 = foldrChunks (B.Chunk . TE.encodeUtf8) B.Empty

encodeUtf8Builder :: Text -> BB.Builder
encodeUtf8Builder = foldrChunks (\c rest -> TE.encodeUtf8Builder c <> rest) mempty

decodeUtf16LEWith, decodeUtf16BEWith, decodeUtf32LEWith, decodeUtf32BEWith
  :: OnDecodeError -> B.ByteString -> Text
decodeUtf16LEWith = decodeUnits (TE.UtfKind 2 True "streamUtf16LE" "UTF-16LE")
decodeUtf16BEWith = decodeUnits (TE.UtfKind 2 False "streamUtf16BE" "UTF-16BE")
decodeUtf32LEWith = decodeUnits (TE.UtfKind 4 True "streamUtf32LE" "UTF-32LE")
decodeUtf32BEWith = decodeUnits (TE.UtfKind 4 False "streamUtf32BE" "UTF-32BE")

decodeUtf16LE, decodeUtf16BE, decodeUtf32LE, decodeUtf32BE :: B.ByteString -> Text
decodeUtf16LE = decodeUtf16LEWith strictDecode
decodeUtf16BE = decodeUtf16BEWith strictDecode
decodeUtf32LE = decodeUtf32LEWith strictDecode
decodeUtf32BE = decodeUtf32BEWith strictDecode

-- The automaton of the text package, which keeps up to 4 bytes. After an error it has all but
-- the first of the 4, and looks for a character of 4 bytes only.
decodeUnits :: TE.UtfKind -> OnDecodeError -> B.ByteString -> Text
decodeUnits kind@(TE.UtfKind size _ func name) onErr bytes =
  pack (go [] (map fromIntegral (B.unpack bytes)))
  where
    msg = "Data.Text.Lazy.Encoding.Fusion." ++ func ++ ": Invalid " ++ name ++ " stream"
    go kept bs
      | n == size || n == 4, Just c <- TE.character kind kept = c : go [] bs
      | otherwise = case bs of
          [] -> if n == 0 then [] else maybe [] (\c -> [c]) (onErr msg Nothing)
          b : rest
            | n < 4 -> go (kept ++ [b]) rest
            | otherwise ->
                maybe id (:) (onErr msg (Just (fromIntegral (head kept)))) (go (drop 1 kept ++ [b]) rest)
      where
        n = length kept

encodeUtf16LE, encodeUtf16BE, encodeUtf32LE, encodeUtf32BE :: Text -> B.ByteString
encodeUtf16LE = encodeChunks TE.encodeUtf16LE
encodeUtf16BE = encodeChunks TE.encodeUtf16BE
encodeUtf32LE = encodeChunks TE.encodeUtf32LE
encodeUtf32BE = encodeChunks TE.encodeUtf32BE

encodeChunks :: (T.Text -> S.ByteString) -> Text -> B.ByteString
encodeChunks encode = foldrChunks (\c rest -> B.chunk (encode c) rest) B.Empty
