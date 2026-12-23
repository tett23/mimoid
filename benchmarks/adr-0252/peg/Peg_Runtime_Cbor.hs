{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE LambdaCase #-}

-- | Writing a 'Json' value or a green CST directly as CBOR (RFC 8949),
-- as @peg-hs parse --format cbor@ writes it (ADR 0107, ADR 0147, ADR 0152).
-- Only writing: there is no decoder of CBOR here.
--
-- This module uses only pure 'Data.ByteString.Builder' operations and
-- avoids GHC-specific @Foreign.*@ or @System.IO@ imports so that it
-- compiles under @mimoid-hs@ as well as GHC.
module Peg.Runtime.Cbor
  ( renderCbor
  , renderParseResultCborPure
  , renderInvalidUtf8ErrorCbor
  ) where

import Data.Bits (shiftL, (.|.))
import qualified Data.ByteString as BS
import qualified Data.ByteString.Builder as B
import qualified Data.ByteString.Lazy as BL
import Data.Char (ord)
import qualified Data.Set as S
import Data.Text (Text)
import qualified Data.Text as T
import qualified Data.Text.Encoding as TE
import Data.Word (Word64, Word8)
import Peg.Runtime.Internal (Expected (..), Pos (..), SyntaxError (..), renderSyntaxError)
import Peg.Runtime.Json (Json (..))
import Peg.Runtime.Syntax
  ( GreenElement (..)
  , GreenNode
  , GreenToken
  , SyntaxKind (..)
  , SyntaxNode
  , errorKind
  , greenNodeChildren
  , greenNodeKind
  , greenTokenKind
  , greenTokenText
  , syntaxGreen
  , syntaxLabel
  , syntaxPos
  , syntaxRange
  )

-- | The CBOR of a value: one data item, as described above.
renderCbor :: Json -> BS.ByteString
renderCbor = BL.toStrict . B.toLazyByteString . item

-- | Directly encode a parse result (CST, optional AST, and syntax errors)
-- from the green tree into CBOR using pure 'B.Builder' without building
-- intermediate 'Json' or 'SyntaxNode' views (ADR 0152).
-- Produces the exact same bytes as 'Peg.Runtime.Cbor.Direct.renderParseResultCbor'.
renderParseResultCborPure
  :: (SyntaxKind -> Text)
  -- ^ @nameOfSyntaxKind@ of the generated module or interpreter
  -> SyntaxNode
  -- ^ root CST node
  -> [SyntaxError]
  -- ^ syntax errors from recovery
  -> Maybe Json
  -- ^ optional AST value
  -> BS.ByteString
renderParseResultCborPure name root errs ast =
  let !hdrNodeRule = buildAsciiBytes [0xa5] ["type", "rule", "kind"]
      !hdrNodeError = buildAsciiBytes [0xa5] ["type", "error", "kind"]
      !hdrToken = buildAsciiBytes [0xa5] ["type", "token", "kind"]
      !hdrLabel = buildAsciiBytes [] ["label"]
      !hdrRangeStart =
        BL.toStrict . B.toLazyByteString $
          cborAscii "range" <> B.word8 0xa2 <> cborAscii "start" <> B.word8 0xa3 <> cborAscii "offset"
      !hdrRangeEnd =
        BL.toStrict . B.toLazyByteString $
          cborAscii "end" <> B.word8 0xa3 <> cborAscii "offset"
      !bsLine = buildAsciiBytes [] ["line"]
      !bsColumn = buildAsciiBytes [] ["column"]
      !bsChildren = buildAsciiBytes [] ["children"]
      !bsText = buildAsciiBytes [] ["text"]
      !bHdrNodeRule = B.byteString hdrNodeRule
      !bHdrNodeError = B.byteString hdrNodeError
      !bHdrToken = B.byteString hdrToken
      !bHdrLabel = B.byteString hdrLabel
      !bHdrRangeStart = B.byteString hdrRangeStart
      !bHdrRangeEnd = B.byteString hdrRangeEnd
      !bKeyLine = B.byteString bsLine
      !bKeyColumn = B.byteString bsColumn
      !bKeyChildren = B.byteString bsChildren
      !bKeyText = B.byteString bsText
      !kindTree = buildKindTree name 0 maxCachedKind

      kindCbor :: SyntaxKind -> B.Builder
      kindCbor (SyntaxKind k)
        | k >= 0 && k <= maxCachedKind = B.byteString (lookupKindTree kindTree k)
        | otherwise = string (name (SyntaxKind k))

      rangeFast :: Pos -> Pos -> B.Builder
      rangeFast (Pos so sl sc) (Pos eo el ec) =
        bHdrRangeStart <> intCbor so <> bKeyLine <> intCbor sl <> bKeyColumn <> intCbor sc
          <> bHdrRangeEnd <> intCbor eo <> bKeyLine <> intCbor el <> bKeyColumn <> intCbor ec

      nodeCbor :: Pos -> Maybe Text -> GreenNode -> (B.Builder, Pos)
      nodeCbor !start label gn =
        let !(kidsBuilder, numKids, end) = elements start (greenNodeChildren gn)
            !hdrB = if greenNodeKind gn == errorKind then bHdrNodeError else bHdrNodeRule
            !kindB = kindCbor (greenNodeKind gn)
            !b =
              hdrB
                <> kindB
                <> bHdrLabel <> maybe cborNull string label
                <> rangeFast start end
                <> bKeyChildren <> headOf 4 (fromIntegral numKids) <> kidsBuilder
         in (b, end)

      elements :: Pos -> [(Maybe Text, GreenElement)] -> (B.Builder, Int, Pos)
      elements !pos [] = (mempty, 0, pos)
      elements !pos ((lbl, el) : rest) =
        let !(b, p') = case el of
              GreenNodeElement gn -> nodeCbor pos lbl gn
              GreenTokenElement gt -> tokenCbor pos lbl gt
            !(bs, n, end) = elements p' rest
         in (b <> bs, n + 1, end)

      tokenCbor :: Pos -> Maybe Text -> GreenToken -> (B.Builder, Pos)
      tokenCbor !pos label gt =
        let !txt = greenTokenText gt
            !end = advance pos txt
            !b =
              bHdrToken
                <> kindCbor (greenTokenKind gt)
                <> bHdrLabel <> maybe cborNull string label
                <> rangeFast pos end
                <> bKeyText <> string txt
         in (b, end)

      !syntaxCbor = fst (nodeCbor (syntaxPos root (fst (syntaxRange root))) (syntaxLabel root) (syntaxGreen root))
   in BL.toStrict . B.toLazyByteString $
        map3
          <> keyCst <> syntaxCbor
          <> keyAst <> (if null errs then maybe cborNull item ast else cborNull)
          <> keyErrors <> headOf 4 (fromIntegral (length errs)) <> foldMap (syntaxErrorCborWith root) errs

-- | Encode an invalid UTF-8 error directly as CBOR without intermediate 'Json' (ADR 0152).
renderInvalidUtf8ErrorCbor :: Pos -> BS.ByteString
renderInvalidUtf8ErrorCbor (Pos o l c) =
  BL.toStrict . B.toLazyByteString $
    map4
      <> keyError <> valInvalidUtf8
      <> keyOffset <> intCbor o
      <> keyLine <> intCbor l
      <> keyColumn <> intCbor c

buildAsciiBytes :: [Word8] -> [String] -> BS.ByteString
buildAsciiBytes prefix strs =
  BL.toStrict . B.toLazyByteString $
    foldMap B.word8 prefix <> foldMap cborAscii strs

maxCachedKind :: Int
maxCachedKind = 255

-- Pure 4-way tree cache for SyntaxKind 0..255 without Data.Array (ADR 0152).
-- Leaves are non-strict so only accessed SyntaxKinds are encoded once.
data KindTree
  = KindLeaf BS.ByteString
  | KindBranch4 !Int !Int !Int KindTree KindTree KindTree KindTree

buildKindTree :: (SyntaxKind -> Text) -> Int -> Int -> KindTree
buildKindTree name lo hi
  | lo == hi = KindLeaf (encodeTextStrict (name (SyntaxKind lo)))
  | otherwise =
      let !spanLen = hi - lo + 1
          !q = spanLen `div` 4
          !m1 = lo + q - 1
          !m2 = lo + 2 * q - 1
          !m3 = lo + 3 * q - 1
       in KindBranch4
            m1
            m2
            m3
            (buildKindTree name lo m1)
            (buildKindTree name (m1 + 1) m2)
            (buildKindTree name (m2 + 1) m3)
            (buildKindTree name (m3 + 1) hi)

lookupKindTree :: KindTree -> Int -> BS.ByteString
lookupKindTree (KindLeaf bs) _ = bs
lookupKindTree (KindBranch4 m1 m2 m3 t1 t2 t3 t4) !k
  | k <= m1 = lookupKindTree t1 k
  | k <= m2 = lookupKindTree t2 k
  | k <= m3 = lookupKindTree t3 k
  | otherwise = lookupKindTree t4 k

encodeTextStrict :: Text -> BS.ByteString
encodeTextStrict = BL.toStrict . B.toLazyByteString . string

-- The position after a text, matching 'Peg.Runtime.Json.advance'.
advance :: Pos -> Text -> Pos
advance = T.foldl' step
  where
    step (Pos !o !l !c) ch
      | ch == '\n' = Pos (o + 1) (l + 1) 1
      | otherwise = Pos (o + utf8Length ch) l (c + 1)
    utf8Length ch
      | ord ch < 0x80 = 1
      | ord ch < 0x800 = 2
      | ord ch < 0x10000 = 3
      | otherwise = 4

syntaxErrorCborWith :: SyntaxNode -> SyntaxError -> B.Builder
syntaxErrorCborWith root e =
  let !exps = S.toAscList (syntaxErrorExpected e)
   in map5
        <> keyRange <> rangeCbor (syntaxErrorPos e) (syntaxPos root (snd (syntaxErrorRange e)))
        <> keyLabel <> maybe cborNull string (syntaxErrorLabel e)
        <> keyMessage <> maybe cborNull string (syntaxErrorMessage e)
        <> keyExpected <> headOf 4 (fromIntegral (length exps)) <> foldMap expectedCbor exps
        <> keyRendered <> string (renderSyntaxError e)
  where
    expectedCbor :: Expected -> B.Builder
    expectedCbor = \case
      ExpectedName t -> map2 <> keyKind <> valName <> keyText <> string t
      ExpectedLiteral t -> map2 <> keyKind <> valLiteral <> keyText <> string t
      ExpectedClass t -> map2 <> keyKind <> valClass <> keyText <> string t
      ExpectedAny -> map2 <> keyKind <> valAny <> keyText <> cborNull
      ExpectedEnd -> map2 <> keyKind <> valEnd <> keyText <> cborNull

{-# INLINE rangeCbor #-}
rangeCbor :: Pos -> Pos -> B.Builder
rangeCbor s e = map2 <> keyStart <> posCbor s <> keyEnd <> posCbor e

{-# INLINE posCbor #-}
posCbor :: Pos -> B.Builder
posCbor (Pos o l c) =
  map3
    <> keyOffset <> intCbor o
    <> keyLine <> intCbor l
    <> keyColumn <> intCbor c

{-# INLINE intCbor #-}
intCbor :: Int -> B.Builder
intCbor n
  | n >= 0 = headOf 0 (fromIntegral n)
  | otherwise = headOf 1 (fromIntegral (-1 - n))

item :: Json -> B.Builder
item = \case
  JNull -> cborNull
  JBool False -> B.word8 0xf4
  JBool True -> B.word8 0xf5
  JNumber n -> intCbor n
  JString s -> string s
  JArray vs -> headOf 4 (fromIntegral (length vs)) <> foldMap item vs
  JObject ms -> headOf 5 (fromIntegral (length ms)) <> foldMap (\(k, v) -> string k <> item v) ms

{-# INLINE string #-}
string :: Text -> B.Builder
string s =
  let !bs = TE.encodeUtf8 s
   in headOf 3 (fromIntegral (BS.length bs)) <> B.byteString bs

-- The head of a data item: the major type and the argument, in its
-- shortest form.
{-# INLINE headOf #-}
headOf :: Word8 -> Word64 -> B.Builder
headOf major n
  | n < 24 = B.word8 (major `shiftL` 5 .|. fromIntegral n)
  | n < 0x100 = initial 24 <> B.word8 (fromIntegral n)
  | n < 0x10000 = initial 25 <> B.word16BE (fromIntegral n)
  | n < 0x100000000 = initial 26 <> B.word32BE (fromIntegral n)
  | otherwise = initial 27 <> B.word64BE n
  where
    initial info = B.word8 (major `shiftL` 5 .|. info)

-- Pre-encoded CBOR headers, keys, and constant values (ADR 0152).

cborAscii :: String -> B.Builder
cborAscii s =
  let !bs = BS.pack (map (fromIntegral . ord) s)
   in B.byteString (BL.toStrict (B.toLazyByteString (headOf 3 (fromIntegral (BS.length bs)) <> B.byteString bs)))

map2, map3, map4, map5, cborNull :: B.Builder
map2 = B.word8 0xa2
map3 = B.word8 0xa3
map4 = B.word8 0xa4
map5 = B.word8 0xa5
cborNull = B.word8 0xf6

keyCst, keyAst, keyErrors :: B.Builder
keyCst = cborAscii "cst"
keyAst = cborAscii "ast"
keyErrors = cborAscii "errors"

keyKind, keyLabel, keyRange, keyText :: B.Builder
keyKind = cborAscii "kind"
keyLabel = cborAscii "label"
keyRange = cborAscii "range"
keyText = cborAscii "text"

keyStart, keyEnd, keyOffset, keyLine, keyColumn :: B.Builder
keyStart = cborAscii "start"
keyEnd = cborAscii "end"
keyOffset = cborAscii "offset"
keyLine = cborAscii "line"
keyColumn = cborAscii "column"

keyMessage, keyExpected, keyRendered, keyError :: B.Builder
keyMessage = cborAscii "message"
keyExpected = cborAscii "expected"
keyRendered = cborAscii "rendered"
keyError = cborAscii "error"

valName, valLiteral, valClass, valAny, valEnd, valInvalidUtf8 :: B.Builder
valName = cborAscii "name"
valLiteral = cborAscii "literal"
valClass = cborAscii "class"
valAny = cborAscii "any"
valEnd = cborAscii "end"
valInvalidUtf8 = cborAscii "invalid UTF-8"
