-- Converting Text to and from byte strings (ADR 0049, ADR 0198), as in text 2.1.3. Well-formed
-- UTF-8 is that of Table 3-7 of the Unicode Standard: no overlong forms, surrogates, or code
-- points above U+10FFFF.
--
-- Only the base library sees the names of the second group (`library_only` in
-- `infer/exports.rs`).
module Data.Text.Encoding
  ( decodeLatin1
  , decodeASCIIPrefix
  , decodeUtf8Lenient
  , decodeUtf8'
  , decodeASCII'
  , decodeUtf8With
  , decodeUtf16LEWith
  , decodeUtf16BEWith
  , decodeUtf32LEWith
  , decodeUtf32BEWith
  , streamDecodeUtf8
  , streamDecodeUtf8With
  , Decoding (..)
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
  , validateUtf8Chunk
  , validateUtf8More
  , decodeUtf8Chunk
  , decodeUtf8More
  , Utf8State
  , startUtf8State
  , StrictBuilder
  , StrictTextBuilder
  , strictBuilderToText
  , textToStrictBuilder

  , decodeUtf8Pieces
  , skipIncomplete
  , builderLength
  , stateBytes
  , UtfKind (..)
  , character
  ) where

import Data.Bits (shiftL, shiftR, (.&.), (.|.))
import qualified Data.ByteString.Builder as BB
import qualified Data.ByteString.Internal as B
import Data.Text.Array (arrayOfBytes, bytesOfArray)
import Data.Text.Encoding.Error
import Data.Text.Internal

prim'bytesGet :: B.Bytes -> Int -> Int

-- The bytes so far of a character that a chunk cuts off.
newtype Utf8State = Utf8State [Int] deriving (Eq)

stateBytes :: Utf8State -> [Int]
stateBytes (Utf8State bs) = bs

-- As GHC shows the state of its automaton.
instance Show Utf8State where
  showsPrec d (Utf8State bs) =
    showParen (d >= 11)
      ( showString "Utf8State {utf8CodePointState = DecoderState "
          . shows (automaton bs)
          . showString ", partialUtf8CodePoint = PartialUtf8CodePoint "
          . shows (toInteger (length bs) * 16777216 + sum (zipWith (*) (map toInteger bs) [65536, 256, 1]))
          . showString "}"
      )

automaton :: [Int] -> Int
automaton bs = case bs of
  [] -> 0
  [b]
    | b < 224 -> 24
    | b == 224 -> 48
    | b == 237 -> 60
    | b < 240 -> 36
    | b == 240 -> 72
    | b == 244 -> 96
    | otherwise -> 84
  [b, _] | b >= 240 -> 36
  _ -> 24

startUtf8State :: Utf8State
startUtf8State = Utf8State []

-- The number of bytes, and the texts. The bytes of a character can be in two of them.
data StrictTextBuilder = StrictTextBuilder !Int ([Text] -> [Text])

type StrictBuilder = StrictTextBuilder

instance Semigroup StrictTextBuilder where
  StrictTextBuilder m f <> StrictTextBuilder n g = StrictTextBuilder (m + n) (f . g)

instance Monoid StrictTextBuilder where
  mempty = StrictTextBuilder 0 id

builderLength :: StrictTextBuilder -> Int
builderLength (StrictTextBuilder n _) = n

strictBuilderToText :: StrictTextBuilder -> Text
strictBuilderToText (StrictTextBuilder _ f) = concatTexts (f [])

textToStrictBuilder :: Text -> StrictTextBuilder
textToStrictBuilder t@(Text _ _ n) = if n == 0 then mempty else StrictTextBuilder n (t :)

bytesBuilder :: B.ByteString -> StrictTextBuilder
bytesBuilder (B.BytesSlice b off n) = textToStrictBuilder (Text (arrayOfBytes b) off n)

encodeUtf8 :: Text -> B.ByteString
encodeUtf8 (Text a off len) = B.BytesSlice (bytesOfArray a) off len

encodeUtf8Builder :: Text -> BB.Builder
encodeUtf8Builder t = BB.byteString (encodeUtf8 t)

invalidUtf8 :: String
invalidUtf8 = "Data.Text.Encoding: Invalid UTF-8 stream"

decodeUtf8' :: B.ByteString -> Either UnicodeException Text
decodeUtf8' b =
  let n = B.length b
  in case validPrefix b of
       -- A text of a part gets its own bytes, so that a short text does not keep long ones.
       (k, _) | k == n -> Right (Text (arrayOfBytes (B.toHostBytes b)) 0 n)
       (k, short) -> Left (DecodeError invalidUtf8 (Just (fromIntegral (B.unsafeIndex b (if short then n - 1 else k)))))

decodeUtf8 :: B.ByteString -> Text
decodeUtf8 = decodeUtf8With strictDecode

decodeUtf8Lenient :: B.ByteString -> Text
decodeUtf8Lenient = decodeUtf8With lenientDecode

decodeUtf8With :: OnDecodeError -> B.ByteString -> Text
decodeUtf8With onErr b = case validPrefix b of
  (k, _) | k == n -> Text (arrayOfBytes (B.toHostBytes b)) 0 n
  _ -> case decodeUtf8Pieces onErr invalidUtf8 startUtf8State b of
    (t, s) -> strictBuilderToText (t <> skipIncomplete onErr invalidUtf8 s)
  where
    n = B.length b

-- The text of the bytes after the state, and the state after them. `onErr` gets each byte that
-- does not begin or go on with a character.
decodeUtf8Pieces
  :: OnDecodeError -> String -> Utf8State -> B.ByteString -> (StrictTextBuilder, Utf8State)
decodeUtf8Pieces onErr msg = go mempty
  where
    go done s b = case validateUtf8More s b of
      (k, Just s') -> (done <> partsUpTo k s b, s')
      (k, Nothing)
        | k < 0 -> go (done <> skipIncomplete onErr msg s) startUtf8State b
        | otherwise ->
            go (done <> partsUpTo k s b <> wrong onErr msg (B.unsafeIndex b k)) startUtf8State
              (B.slice (k + 1) (B.length b - k - 1) b)

partsUpTo :: Int -> Utf8State -> B.ByteString -> StrictTextBuilder
partsUpTo k s b
  | k <= 0 = mempty
  | otherwise = bytesBuilder (B.fromBytes (stateBytes s)) <> bytesBuilder (B.slice 0 k b)

-- An exception of `onErr` is that of the last byte.
skipIncomplete :: OnDecodeError -> String -> Utf8State -> StrictTextBuilder
skipIncomplete onErr msg s = foldr after mempty (stateBytes s)
  where
    after b rest = rest `seq` (wrong onErr msg b <> rest)

wrong :: OnDecodeError -> String -> Int -> StrictTextBuilder
wrong onErr msg b = maybe mempty (textToStrictBuilder . singleton) (onErr msg (Just (fromIntegral b)))

-- The text of a chunk, its last bytes that are not a whole character, and what to do with the
-- next chunk.
data Decoding = Some !Text !B.ByteString (B.ByteString -> Decoding)

instance Show Decoding where
  showsPrec d (Some t b _) =
    showParen (d > 10)
      (showString "Some " . showsPrec 11 (unpackOnto t "") . showChar ' ' . showsPrec 11 b . showString " _")

streamDecodeUtf8 :: B.ByteString -> Decoding
streamDecodeUtf8 = streamDecodeUtf8With strictDecode

streamDecodeUtf8With :: OnDecodeError -> B.ByteString -> Decoding
streamDecodeUtf8With onErr = go startUtf8State
  where
    go s b = case decodeUtf8Pieces onErr invalidUtf8 s b of
      (t, s') -> Some (strictBuilderToText t) (B.fromBytes (stateBytes s')) (go s')

-- The length of the longest well-formed prefix, and the state after the chunk, if its rest is
-- the start of a character that the chunk cuts off.
validateUtf8Chunk :: B.ByteString -> (Int, Maybe Utf8State)
validateUtf8Chunk = validateUtf8More startUtf8State

-- The same after a state. The number is less than 0 if the character of the state does not end.
validateUtf8More :: Utf8State -> B.ByteString -> (Int, Maybe Utf8State)
validateUtf8More (Utf8State []) b = case validPrefix b of
  (k, True) -> (k, Just (Utf8State (B.toBytes (B.slice k (B.length b - k) b))))
  (k, False) -> (k, if k == B.length b then Just startUtf8State else Nothing)
validateUtf8More s@(Utf8State bs) b
  | B.length b == 0 = (negate have, Just s)
  | otherwise = case validPrefix start of
      (0, True) -> (negate have, Just (Utf8State (B.toBytes start)))
      (0, False) -> (negate have, Nothing)
      (k, _) ->
        let used = firstLength start - have
        in case validateUtf8Chunk (B.slice used (B.length b - used) b) of
             (n, s') -> k `seq` (used + n, s')
  where
    have = length bs
    start = B.fromBytes (bs ++ B.toBytes (B.slice 0 (min 3 (B.length b)) b))

-- The number of the bytes of the first character, which is well formed.
firstLength :: B.ByteString -> Int
firstLength b = let x = B.unsafeIndex b 0 in if x < 128 then 1 else if x < 224 then 2 else if x < 240 then 3 else 4

decodeUtf8Chunk :: B.ByteString -> (StrictTextBuilder, B.ByteString, Maybe Utf8State)
decodeUtf8Chunk = decodeUtf8More startUtf8State

decodeUtf8More :: Utf8State -> B.ByteString -> (StrictTextBuilder, B.ByteString, Maybe Utf8State)
decodeUtf8More s b = case validateUtf8More s b of
  (k, s') -> let k' = max 0 k in (partsUpTo k s b, B.slice k' (B.length b - k') b, s')

-- The bytes before the first that is not ASCII, and the rest.
decodeASCIIPrefix :: B.ByteString -> (Text, B.ByteString)
decodeASCIIPrefix b = (ownText (B.slice 0 k b), B.slice k (n - k) b)
  where
    n = B.length b
    k = go 0
    go i = if i < n && B.unsafeIndex b i < 128 then go (i + 1) else i

ownText :: B.ByteString -> Text
ownText b = Text (arrayOfBytes (B.toHostBytes b)) 0 (B.length b)

decodeASCII' :: B.ByteString -> Maybe Text
decodeASCII' b = case decodeASCIIPrefix b of
  (t, rest) -> if B.length rest == 0 then Just t else Nothing

decodeASCII :: B.ByteString -> Text
decodeASCII b = case decodeASCIIPrefix b of
  (t, rest)
    | B.length rest == 0 -> t
    | otherwise ->
        error ("decodeASCII: detected non-ASCII codepoint " ++ show (B.unsafeIndex rest 0)
          ++ " at position " ++ show (B.length b - B.length rest))

decodeLatin1 :: B.ByteString -> Text
decodeLatin1 b = pack (map prim'chr (B.toBytes b))

-- The bytes of a unit, the lowest first or last, and the names in the errors.
data UtfKind = UtfKind Int Bool String String

utf16LE, utf16BE, utf32LE, utf32BE :: UtfKind
utf16LE = UtfKind 2 True "streamUtf16LE" "UTF-16LE"
utf16BE = UtfKind 2 False "streamUtf16BE" "UTF-16BE"
utf32LE = UtfKind 4 True "streamUtf32LE" "UTF-32LE"
utf32BE = UtfKind 4 False "streamUtf32BE" "UTF-32BE"

-- The character of these bytes, if they are all the bytes of one.
character :: UtfKind -> [Int] -> Maybe Char
character (UtfKind size lowFirst _ _) bs = case (size, map unit (units bs)) of
  (2, [x]) | x < 0xD800 || x > 0xDFFF -> Just (prim'chr x)
  (2, [x, y])
    | x >= 0xD800 && x <= 0xDBFF && y >= 0xDC00 && y <= 0xDFFF ->
        Just (prim'chr (shiftL (x - 0xD800) 10 + (y - 0xDC00) + 0x10000))
  (4, [x]) | x < 0xD800 || (x > 0xDFFF && x <= 0x10FFFF) -> Just (prim'chr x)
  _ -> Nothing
  where
    units xs = if null xs then [] else case splitAt size xs of (u, rest) -> u : units rest
    unit u
      | length u < size = 0xD800
      | otherwise = foldl (\acc x -> shiftL acc 8 .|. x) 0 (if lowFirst then reverse u else u)

decodeUnits :: UtfKind -> OnDecodeError -> B.ByteString -> Text
decodeUnits kind@(UtfKind size _ func name) onErr b = pack (go (B.toBytes b))
  where
    msg = "Data.Text.Internal.Encoding.Fusion." ++ func ++ ": Invalid " ++ name ++ " stream"
    go [] = []
    go bs = case splitAt size bs of
      (u, rest) -> case character kind u of
        Just c -> c : go rest
        Nothing -> case splitAt 4 bs of
          (u4, rest4) | size == 2, Just c <- character kind u4 -> c : go rest4
          _ -> maybe id (:) (onErr msg Nothing) (go (drop 1 bs))

decodeUtf16LEWith, decodeUtf16BEWith, decodeUtf32LEWith, decodeUtf32BEWith
  :: OnDecodeError -> B.ByteString -> Text
decodeUtf16LEWith = decodeUnits utf16LE
decodeUtf16BEWith = decodeUnits utf16BE
decodeUtf32LEWith = decodeUnits utf32LE
decodeUtf32BEWith = decodeUnits utf32BE

decodeUtf16LE, decodeUtf16BE, decodeUtf32LE, decodeUtf32BE :: B.ByteString -> Text
decodeUtf16LE = decodeUtf16LEWith strictDecode
decodeUtf16BE = decodeUtf16BEWith strictDecode
decodeUtf32LE = decodeUtf32LEWith strictDecode
decodeUtf32BE = decodeUtf32BEWith strictDecode

encodeUtf16LE, encodeUtf16BE, encodeUtf32LE, encodeUtf32BE :: Text -> B.ByteString
encodeUtf16LE = encodeUnits (\n -> concatMap (\x -> [x .&. 255, shiftR x 8]) (surrogates n))
encodeUtf16BE = encodeUnits (\n -> concatMap (\x -> [shiftR x 8, x .&. 255]) (surrogates n))
encodeUtf32LE = encodeUnits (\n -> [n .&. 255, shiftR n 8 .&. 255, shiftR n 16, 0])
encodeUtf32BE = encodeUnits (\n -> [0, shiftR n 16, shiftR n 8 .&. 255, n .&. 255])

encodeUnits :: (Int -> [Int]) -> Text -> B.ByteString
encodeUnits units t = B.fromBytes (concatMap (units . prim'ord) (unpackOnto t ""))

surrogates :: Int -> [Int]
surrogates n
  | n < 0x10000 = [n]
  | otherwise = let m = n - 0x10000 in [0xD800 + shiftR m 10, 0xDC00 + (m .&. 1023)]

-- The number of the well-formed bytes at the start, and whether the bytes after them are
-- the start of a character cut off at the end.
validPrefix :: B.ByteString -> (Int, Bool)
validPrefix (B.BytesSlice b off n) = go off
  where
    end = off + n
    go i =
      if i >= end
        then (i - off, False)
        else case step b end i of
          Good k -> go (i + k)
          Bad _ -> (i - off, False)
          Short -> (i - off, True)

data Step = Good Int | Bad Int | Short

-- The character at byte `i`: well formed of `k` bytes, ill formed with a maximal
-- subpart of `k` bytes, or cut off by `end`, the index after the last byte.
step :: B.Bytes -> Int -> Int -> Step
step b end i
  | b0 < 128 = Good 1
  | b0 >= 194 && b0 <= 223 = conts 1 [(128, 191)]
  | b0 == 224 = conts 1 [(160, 191), (128, 191)]
  | b0 >= 225 && b0 <= 236 = conts 1 [(128, 191), (128, 191)]
  | b0 == 237 = conts 1 [(128, 159), (128, 191)]
  | b0 >= 238 && b0 <= 239 = conts 1 [(128, 191), (128, 191)]
  | b0 == 240 = conts 1 [(144, 191), (128, 191), (128, 191)]
  | b0 >= 241 && b0 <= 243 = conts 1 [(128, 191), (128, 191), (128, 191)]
  | b0 == 244 = conts 1 [(128, 143), (128, 191), (128, 191)]
  | otherwise = Bad 1
  where
    b0 = prim'bytesGet b i
    conts k [] = Good k
    conts k ((lo, hi) : rest)
      | i + k >= end = Short
      | otherwise =
          let x = prim'bytesGet b (i + k)
          in if x >= lo && x <= hi then conts (k + 1) rest else Bad k
