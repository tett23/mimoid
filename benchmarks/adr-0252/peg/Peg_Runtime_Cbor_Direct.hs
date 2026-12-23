{-# OPTIONS_GHC -O2 #-}
{-# LANGUAGE BangPatterns #-}
{-# LANGUAGE LambdaCase #-}
{-# LANGUAGE MagicHash #-}
{-# LANGUAGE OverloadedStrings #-}
{-# LANGUAGE UnboxedTuples #-}

-- | Direct CBOR encoding from the green CST and streaming CBOR output
-- using GHC-specific 'Foreign.*' and 'System.IO.Handle' APIs (ADR 0144,
-- ADR 0147, ADR 0150).
module Peg.Runtime.Cbor.Direct
  ( hPutCbor
  , renderParseResultCbor
  , hPutParseResultCbor
  ) where

import Control.Exception (onException)
import Control.Monad (when)
import Data.Array (Array, listArray, (!))
import Data.Array.Byte (ByteArray (..))
import Data.Bits (shiftL, shiftR, (.|.))
import qualified Data.ByteString as BS
import qualified Data.ByteString.Builder as B
import qualified Data.ByteString.Builder.Internal as BI
import qualified Data.ByteString.Internal as BSI
import qualified Data.ByteString.Lazy as BL
import qualified Data.ByteString.Unsafe as BSU
import qualified Data.Set as S
import Data.Text (Text)
import qualified Data.Text.Encoding as TE
import qualified Data.Text.Foreign as TF
import Data.Text.Internal (Text (..))
import Data.Word (Word64, Word8)
import Foreign.Marshal.Alloc (allocaBytes, free, mallocBytes, reallocBytes)
import Foreign.Marshal.Utils (copyBytes)
import Foreign.Ptr (castPtr, minusPtr, nullPtr, plusPtr)
import Foreign.Storable (peekByteOff, poke, pokeByteOff)
import GHC.Exts
  ( Addr#
  , ByteArray#
  , Int (..)
  , Int#
  , Ptr (..)
  , RealWorld
  , State#
  , Word#
  , copyAddrToAddrNonOverlapping#
  , copyByteArrayToAddr#
  , indexWord8Array#
  , int2Word#
  , isTrue#
  , keepAlive#
  , ltWord#
  , minusAddr#
  , or#
  , plusAddr#
  , readAddrOffAddr#
  , readIntOffAddr#
  , uncheckedShiftL#
  , uncheckedShiftRL#
  , word2Int#
  , word8ToWord#
  , wordToWord8#
  , writeIntOffAddr#
  , writeWord8OffAddr#
  , (*#)
  , (+#)
  , (-#)
  , (<#)
  , (<=#)
  , (==#)
  , (>=#)
  )
import GHC.ForeignPtr (ForeignPtr (..))
import GHC.IO (IO (..), unIO)
import System.IO (Handle)
import System.IO.Unsafe (unsafeDupablePerformIO)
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

-- | Write one CBOR data item to a handle using its current buffering.
-- The handle stays open, and the bytes match 'Peg.Runtime.Cbor.renderCbor'.
hPutCbor :: Handle -> Json -> IO ()
hPutCbor handle = B.hPutBuilder handle . item

-- | Directly encode a parse result (CST, optional AST, and syntax errors)
-- as CBOR without constructing an intermediate 'Json' tree (ADR 0144).
-- Produces the exact same bytes as @'Peg.Runtime.Cbor.renderCbor' . 'Peg.Runtime.Json.parseResultJson'@.
renderParseResultCbor
  :: (SyntaxKind -> Text)
  -- ^ @nameOfSyntaxKind@ of the generated module or interpreter
  -> SyntaxNode
  -- ^ root CST node
  -> [SyntaxError]
  -- ^ syntax errors from recovery
  -> Maybe Json
  -- ^ optional AST value
  -> BS.ByteString
renderParseResultCbor name root errs ast =
  unsafeDupablePerformIO (renderParseResultCborIO name root errs ast)

renderParseResultCborIO :: (SyntaxKind -> Text) -> SyntaxNode -> [SyntaxError] -> Maybe Json -> IO BS.ByteString
renderParseResultCborIO name root errs ast =
  allocaBytes 24 $ \statePtr@(Ptr statePtr#) ->
    allocaBytes 24 $ \metaStatePtr@(Ptr metaStatePtr#) -> do
      let initCap = max 65536 (min (64 * 1024 * 1024) (snd (syntaxRange root) * 64))
          initMetaCap = max 256 (min (1024 * 1024) (snd (syntaxRange root) + 1))
      initBase <- mallocBytes initCap
      initMetaBase <- mallocBytes (initMetaCap * 32)
      pokeByteOff statePtr 0 initBase
      pokeByteOff statePtr 8 (0 :: Int)
      pokeByteOff statePtr 16 initCap
      pokeByteOff metaStatePtr 0 initMetaBase
      pokeByteOff metaStatePtr 8 (0 :: Int)
      pokeByteOff metaStatePtr 16 initMetaCap
      let cleanup = do
            peekByteOff statePtr 0 >>= \(b :: Ptr Word8) -> free b
            peekByteOff metaStatePtr 0 >>= \(m :: Ptr Word8) -> free m
      flip onException cleanup $ do
        let {-# NOINLINE ensureGrow #-}
            ensureGrow :: Int -> Int -> Int -> IO (Ptr Word8)
            ensureGrow len cap needed = do
              let !newCap = max (cap * 2) (len + needed)
              base <- peekByteOff statePtr 0 :: IO (Ptr Word8)
              base' <- reallocBytes base newCap
              pokeByteOff statePtr 0 base'
              pokeByteOff statePtr 16 newCap
              pure (base' `plusPtr` len)

            {-# NOINLINE growMeta #-}
            growMeta :: Int -> IO ()
            growMeta cap = do
              let !newCap = cap * 2
              mbase <- peekByteOff metaStatePtr 0 :: IO (Ptr Word8)
              mbase' <- reallocBytes mbase (newCap * 32)
              pokeByteOff metaStatePtr 0 mbase'
              pokeByteOff metaStatePtr 16 newCap

            {-# INLINE allocMetaSlot# #-}
            allocMetaSlot# :: State# RealWorld -> (# State# RealWorld, Int# #)
            allocMetaSlot# s0 =
              case readIntOffAddr# metaStatePtr# 1# s0 of
                (# s1, cnt# #) ->
                  case readIntOffAddr# metaStatePtr# 2# s1 of
                    (# s2, cap# #) ->
                      let !s3 =
                            if isTrue# (cnt# <# cap#)
                              then s2
                              else case unIO (growMeta (I# cap#)) s2 of (# s', _ #) -> s'
                          !s4 = writeIntOffAddr# metaStatePtr# 1# (cnt# +# 1#) s3
                       in (# s4, cnt# #)

            fillMeta# :: Pos# -> GreenNode -> State# RealWorld -> (# State# RealWorld, Pos# #)
            fillMeta# start# gn s0 =
              case allocMetaSlot# s0 of
                (# s1, idx# #) ->
                  let goKids n# pos# [] s = (# s, n#, pos# #)
                      goKids n# pos# ((_, el) : rest) s =
                        case el of
                          GreenNodeElement c ->
                            case fillMeta# pos# c s of
                              (# s', pos'# #) -> goKids (n# +# 1#) pos'# rest s'
                          GreenTokenElement t ->
                            let !pos'# = advance# pos# (greenTokenText t)
                             in goKids (n# +# 1#) pos'# rest s
                   in case goKids 0# start# (greenNodeChildren gn) s1 of
                        (# s2, numKids#, (# eo#, el#, ec# #) #) ->
                          case readAddrOffAddr# metaStatePtr# 0# s2 of
                            (# s3, mbase# #) ->
                              let !off# = idx# *# 4#
                                  !s4 = writeIntOffAddr# mbase# off# numKids# s3
                                  !s5 = writeIntOffAddr# mbase# (off# +# 1#) eo# s4
                                  !s6 = writeIntOffAddr# mbase# (off# +# 2#) el# s5
                                  !s7 = writeIntOffAddr# mbase# (off# +# 3#) ec# s6
                               in (# s7, (# eo#, el#, ec# #) #)

            {-# INLINE nextMeta# #-}
            nextMeta# :: State# RealWorld -> (# State# RealWorld, Int#, Pos# #)
            nextMeta# s0 =
              case readIntOffAddr# metaStatePtr# 1# s0 of
                (# s1, idx# #) ->
                  let !s2 = writeIntOffAddr# metaStatePtr# 1# (idx# +# 1#) s1
                   in case readAddrOffAddr# metaStatePtr# 0# s2 of
                        (# s3, mbase# #) ->
                          let !off# = idx# *# 4#
                           in case readIntOffAddr# mbase# off# s3 of
                                (# s4, numKids# #) ->
                                  case readIntOffAddr# mbase# (off# +# 1#) s4 of
                                    (# s5, eo# #) ->
                                      case readIntOffAddr# mbase# (off# +# 2#) s5 of
                                        (# s6, el# #) ->
                                          case readIntOffAddr# mbase# (off# +# 3#) s6 of
                                            (# s7, ec# #) -> (# s7, numKids#, (# eo#, el#, ec# #) #)

            {-# INLINE ensure# #-}
            ensure# :: Int# -> State# RealWorld -> (# State# RealWorld, Addr# #)
            ensure# needed# s0 =
              case readIntOffAddr# statePtr# 1# s0 of
                (# s1, len# #) ->
                  case readIntOffAddr# statePtr# 2# s1 of
                    (# s2, cap# #) ->
                      if isTrue# ((len# +# needed#) <=# cap#)
                        then case readAddrOffAddr# statePtr# 0# s2 of
                          (# s3, base# #) -> (# s3, plusAddr# base# len# #)
                        else case unIO (ensureGrow (I# len#) (I# cap#) (I# needed#)) s2 of
                          (# s3, Ptr p# #) -> (# s3, p# #)

            {-# INLINE writeWith# #-}
            writeWith# :: Int# -> (Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)) -> State# RealWorld -> State# RealWorld
            writeWith# maxBytes# f s0 =
              case ensure# maxBytes# s0 of
                (# s1, p# #) ->
                  case f p# s1 of
                    (# s2, p'# #) ->
                      case readAddrOffAddr# statePtr# 0# s2 of
                        (# s3, base# #) -> writeIntOffAddr# statePtr# 1# (minusAddr# p'# base#) s3

            {-# INLINE writeWith #-}
            writeWith :: Int -> (Ptr Word8 -> IO (Ptr Word8)) -> IO ()
            writeWith (I# maxBytes#) f = IO $ \s0 ->
              case ensure# maxBytes# s0 of
                (# s1, p# #) ->
                  case unIO (f (Ptr p#)) s1 of
                    (# s2, Ptr p'# #) ->
                      case readAddrOffAddr# statePtr# 0# s2 of
                        (# s3, base# #) ->
                          (# writeIntOffAddr# statePtr# 1# (minusAddr# p'# base#) s3, () #)

            kindCache :: Array Int BS.ByteString
            kindCache = listArray (0, maxCachedKind) [encodeTextStrict (name (SyntaxKind k)) | k <- [0 .. maxCachedKind]]

            {-# INLINE kindCborBS #-}
            kindCborBS :: SyntaxKind -> BS.ByteString
            kindCborBS (SyntaxKind k)
              | k >= 0 && k <= maxCachedKind = kindCache ! k
              | otherwise = encodeTextStrict (name (SyntaxKind k))

            encodeTextStrict :: Text -> BS.ByteString
            encodeTextStrict s = BL.toStrict (B.toLazyByteString (string s))

            nodeDirect :: Pos# -> Maybe Text -> GreenNode -> State# RealWorld -> (# State# RealWorld, Pos# #)
            nodeDirect start# label gn s0 =
              let !(# s0', numKids#, end# #) = nextMeta# s0
                  !isErr = greenNodeKind gn == errorKind
                  !kindBytes = kindCborBS (greenNodeKind gn)
                  !(I# kindLen#) = BS.length kindBytes
                  !(I# lblLen#) = maybe 0 TF.lengthWord8 label
                  !hdrMax# = 155# +# (if isErr then 6# else 5#) +# kindLen# +# lblLen#
                  !s1 = writeWith# hdrMax# (\p0 s ->
                    let !(# sa, p1 #) = pokeByte# 0xa5## p0 s
                        !(# sb, p2 #) = pokeLit# "\100type"# 5# p1 sa
                        !(# sc, p3 #) = if isErr
                                          then pokeLit# "\101error"# 6# p2 sb
                                          else pokeLit# "\100rule"# 5# p2 sb
                        !(# sd, p4 #) = pokeLit# "\100kind"# 5# p3 sc
                        !(# se, p5 #) = pokeBS# kindBytes p4 sd
                        !(# sf, p6 #) = pokeLit# "\101label"# 6# p5 se
                        !(# sg, p7 #) = case label of
                                          Nothing -> pokeByte# 0xf6## p6 sf
                                          Just lbl -> pokeText# lbl p6 sf
                        !(# sh, p8 #) = pokeLit# "\101range"# 6# p7 sg
                        !(# si, p9 #) = pokeRange# start# end# p8 sh
                        !(# sj, p10 #) = pokeLit# "\104children"# 9# p9 si
                     in pokeHeadOf# 4## (int2Word# numKids#) p10 sj) s0'
                  goKids _ [] s = s
                  goKids pos# ((lbl, el) : rest) s =
                    let !(# s', pos'# #) = case el of
                          GreenNodeElement c -> nodeDirect pos# lbl c s
                          GreenTokenElement t -> tokenDirect pos# lbl t s
                     in goKids pos'# rest s'
                  !s2 = goKids start# (greenNodeChildren gn) s1
               in (# s2, end# #)

            tokenDirect :: Pos# -> Maybe Text -> GreenToken -> State# RealWorld -> (# State# RealWorld, Pos# #)
            tokenDirect pos# label gt s0 =
              let !txt = greenTokenText gt
                  !end# = advance# pos# txt
                  !kindBytes = kindCborBS (greenTokenKind gt)
                  !(I# kindLen#) = BS.length kindBytes
                  !(I# txtLen#) = TF.lengthWord8 txt
                  !(I# lblLen#) = maybe 0 TF.lengthWord8 label
                  !maxBytes# = 148# +# kindLen# +# lblLen# +# txtLen#
                  !s1 = writeWith# maxBytes# (\p0 s ->
                    let !(# sa, p1 #) = pokeByte# 0xa5## p0 s
                        !(# sb, p2 #) = pokeLit# "\100type"# 5# p1 sa
                        !(# sc, p3 #) = pokeLit# "\101token"# 6# p2 sb
                        !(# sd, p4 #) = pokeLit# "\100kind"# 5# p3 sc
                        !(# se, p5 #) = pokeBS# kindBytes p4 sd
                        !(# sf, p6 #) = pokeLit# "\101label"# 6# p5 se
                        !(# sg, p7 #) = case label of
                                          Nothing -> pokeByte# 0xf6## p6 sf
                                          Just lbl -> pokeText# lbl p6 sf
                        !(# sh, p8 #) = pokeLit# "\101range"# 6# p7 sg
                        !(# si, p9 #) = pokeRange# pos# end# p8 sh
                        !(# sj, p10 #) = pokeLit# "\100text"# 5# p9 si
                     in pokeText# txt p10 sj) s0
               in (# s1, end# #)

            writeBuilder :: B.Builder -> IO ()
            writeBuilder b =
              BL.foldrChunks
                (\c next -> writeWith (BS.length c) (`pokeBS` c) >> next)
                (pure ())
                (B.toLazyByteString b)

        let !(Pos (I# so#) (I# sl#) (I# sc#)) = syntaxPos root (fst (syntaxRange root))
            !rootStart# = (# so#, sl#, sc# #)
        IO (\s0 -> case fillMeta# rootStart# (syntaxGreen root) s0 of (# s1, _ #) -> (# s1, () #))
        pokeByteOff metaStatePtr 8 (0 :: Int)
        writeWith 5 $ \p0 -> do
          p1 <- pokeByte p0 0xa3
          pokeBS p1 keyCstBS
        IO (\s0 -> case nodeDirect rootStart# (syntaxLabel root) (syntaxGreen root) s0 of (# s1, _ #) -> (# s1, () #))
        peekByteOff metaStatePtr 0 >>= \(m :: Ptr Word8) -> free m
        pokeByteOff metaStatePtr 0 (nullPtr :: Ptr Word8)
        writeWith 16 $ \p0 -> do
          p1 <- pokeBS p0 keyAstBS
          if null errs
            then maybe (pokeByte p1 0xf6) (\_ -> pure p1) ast
            else pokeByte p1 0xf6
        when (null errs) $
          maybe (pure ()) (writeBuilder . item) ast
        writeWith 16 $ \p0 -> do
          p1 <- pokeBS p0 keyErrorsBS
          pokeHeadOf p1 4 (fromIntegral (length errs))
        mapM_ (writeBuilder . syntaxErrorCborWith root) errs
        finalLen <- peekByteOff statePtr 8 :: IO Int
        base <- peekByteOff statePtr 0 :: IO (Ptr Word8)
        if finalLen == 0
          then free base >> pure BS.empty
          else do
            base' <- reallocBytes base finalLen
            BSU.unsafePackMallocCStringLen (castPtr base', finalLen)

-- | Stream a parse result directly as CBOR to a handle using its current
-- buffering (ADR 0144). The handle stays open, and the bytes match
-- 'renderParseResultCbor'.
hPutParseResultCbor
  :: Handle
  -> (SyntaxKind -> Text)
  -> SyntaxNode
  -> [SyntaxError]
  -> Maybe Json
  -> IO ()
hPutParseResultCbor handle name root errs ast =
  B.hPutBuilder handle (parseResultCbor name root errs ast)

maxCachedKind :: Int
maxCachedKind = 255

parseResultCbor :: (SyntaxKind -> Text) -> SyntaxNode -> [SyntaxError] -> Maybe Json -> B.Builder
parseResultCbor name root errs ast =
  map3
    <> keyCst <> syntaxCbor
    <> keyAst <> (if null errs then maybe cborNull item ast else cborNull)
    <> keyErrors <> headOf 4 (fromIntegral (length errs)) <> foldMap syntaxErrorCbor errs
  where
    kindCache :: Array Int BS.ByteString
    kindCache = listArray (0, maxCachedKind) [encodeTextStrict (name (SyntaxKind k)) | k <- [0 .. maxCachedKind]]

    encodeTextStrict :: Text -> BS.ByteString
    encodeTextStrict s = BL.toStrict (B.toLazyByteString (string s))

    syntaxCbor :: B.Builder
    syntaxCbor = fst (nodeCbor (syntaxPos root (fst (syntaxRange root))) (syntaxLabel root) (syntaxGreen root))

    nodeCbor :: Pos -> Maybe Text -> GreenNode -> (B.Builder, Pos)
    nodeCbor !start label gn =
      let !(kidsBuilder, numKids, end) = elements start (greenNodeChildren gn)
          !typeBytes = if greenNodeKind gn == errorKind then valErrorBS else valRuleBS
          !kindBytes = kindCborBS (greenNodeKind gn)
          !lblLen = maybe 0 TF.lengthWord8 label
          !headerB =
            if lblLen <= 2048
              then
                let !maxBytes = 1 + 6 + BS.length typeBytes + 6 + BS.length kindBytes + 7 + 9 + lblLen + 7 + 105 + 10 + 9
                 in writeBounded maxBytes $ \p0 -> do
                      p1 <- pokeByte p0 0xa5
                      p2 <- pokeBS p1 keyTypeBS
                      p3 <- pokeBS p2 typeBytes
                      p4 <- pokeBS p3 keyKindBS
                      p5 <- pokeBS p4 kindBytes
                      p6 <- pokeBS p5 keyLabelBS
                      p7 <- maybe (pokeByte p6 0xf6) (pokeText p6) label
                      p8 <- pokeBS p7 keyRangeBS
                      p9 <- pokeRange p8 start end
                      p10 <- pokeBS p9 keyChildrenBS
                      pokeHeadOf p10 4 (fromIntegral numKids)
              else
                map5
                  <> keyType <> B.byteString typeBytes
                  <> keyKind <> B.byteString kindBytes
                  <> keyLabel <> maybe cborNull string label
                  <> keyRange <> rangeCbor start end
                  <> B.byteString keyChildrenBS <> headOf 4 (fromIntegral numKids)
       in (headerB <> kidsBuilder, end)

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
          !(Pos (I# o#) (I# l#) (I# c#)) = pos
          !(# eo#, el#, ec# #) = advance# (# o#, l#, c# #) txt
          !end = Pos (I# eo#) (I# el#) (I# ec#)
          !kindBytes = kindCborBS (greenTokenKind gt)
          !txtLen = TF.lengthWord8 txt
          !lblLen = maybe 0 TF.lengthWord8 label
          !b =
            if txtLen <= 2048 && lblLen <= 2048
              then
                let !maxBytes = 1 + 6 + BS.length valTokenBS + 6 + BS.length kindBytes + 7 + 9 + lblLen + 7 + 105 + 6 + 9 + txtLen
                 in writeBounded maxBytes $ \p0 -> do
                      p1 <- pokeByte p0 0xa5
                      p2 <- pokeBS p1 keyTypeBS
                      p3 <- pokeBS p2 valTokenBS
                      p4 <- pokeBS p3 keyKindBS
                      p5 <- pokeBS p4 kindBytes
                      p6 <- pokeBS p5 keyLabelBS
                      p7 <- maybe (pokeByte p6 0xf6) (pokeText p6) label
                      p8 <- pokeBS p7 keyRangeBS
                      p9 <- pokeRange p8 pos end
                      p10 <- pokeBS p9 keyTextBS
                      pokeText p10 txt
              else
                map5
                  <> keyType <> B.byteString valTokenBS
                  <> keyKind <> B.byteString kindBytes
                  <> keyLabel <> maybe cborNull string label
                  <> keyRange <> rangeCbor pos end
                  <> keyText <> string txt
       in (b, end)

    {-# INLINE kindCborBS #-}
    kindCborBS :: SyntaxKind -> BS.ByteString
    kindCborBS (SyntaxKind k)
      | k >= 0 && k <= maxCachedKind = kindCache ! k
      | otherwise = encodeTextStrict (name (SyntaxKind k))

    syntaxErrorCbor :: SyntaxError -> B.Builder
    syntaxErrorCbor = syntaxErrorCborWith root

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

type Pos# = (# Int#, Int#, Int# #)

-- The position after a text, matching 'Peg.Runtime.Json.advance'.
{-# INLINE advance# #-}
advance# :: Pos# -> Text -> Pos#
advance# (# o#, l0#, c0# #) (Text (ByteArray ba#) (I# off#) (I# len#)) =
  go off# l0# c0#
  where
    end# = off# +# len#
    go :: Int# -> Int# -> Int# -> Pos#
    go i# l# c#
      | isTrue# (i# >=# end#) = (# o# +# len#, l#, c# #)
      | otherwise =
          let !b# = word2Int# (word8ToWord# (indexWord8Array# ba# i#))
           in if isTrue# (b# <# 0x80#)
                then
                  if isTrue# (b# ==# 0x0a#)
                    then go (i# +# 1#) (l# +# 1#) 1#
                    else
                      let !i'# = scanAscii# ba# (i# +# 1#) end#
                       in go i'# l# (c# +# (i'# -# i#))
                else
                  let !charLen#
                        | isTrue# (b# <# 0xe0#) = 2#
                        | isTrue# (b# <# 0xf0#) = 3#
                        | otherwise = 4#
                   in go (i# +# charLen#) l# (c# +# 1#)

scanAscii# :: ByteArray# -> Int# -> Int# -> Int#
scanAscii# ba# i# end#
  | isTrue# (i# >=# end#) = i#
  | otherwise =
      let !b# = word2Int# (word8ToWord# (indexWord8Array# ba# i#))
       in if isTrue# (b# <# 0x80#)
            then
              if isTrue# (b# ==# 0x0a#)
                then i#
                else scanAscii# ba# (i# +# 1#) end#
            else i#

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
  let !len = TF.lengthWord8 s
   in headOf 3 (fromIntegral len)
        <> if len > 4096
          then B.byteString (TE.encodeUtf8 s)
          else TE.encodeUtf8Builder s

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

-- Pre-encoded CBOR headers, keys, and constant values (ADR 0144).

{-# INLINE writeBounded #-}
writeBounded :: Int -> (Ptr Word8 -> IO (Ptr Word8)) -> B.Builder
writeBounded maxBytes f = BI.builder step
  where
    step k (BI.BufferRange op ope)
      | ope `minusPtr` op < maxBytes = pure (BI.bufferFull maxBytes op (step k))
      | otherwise = do
          op' <- f op
          k (BI.BufferRange op' ope)

{-# INLINE pokeByte #-}
pokeByte :: Ptr Word8 -> Word8 -> IO (Ptr Word8)
pokeByte p w = poke p w >> pure (p `plusPtr` 1)

{-# INLINE pokeBS #-}
pokeBS :: Ptr Word8 -> BS.ByteString -> IO (Ptr Word8)
pokeBS p bs = BSU.unsafeUseAsCStringLen bs $ \(src, len) -> do
  copyBytes p (castPtr src) len
  pure (p `plusPtr` len)

{-# INLINE pokeHeadOf #-}
pokeHeadOf :: Ptr Word8 -> Word8 -> Word64 -> IO (Ptr Word8)
pokeHeadOf p major n
  | n < 24 = poke p (tag .|. fromIntegral n) >> pure (p `plusPtr` 1)
  | n < 0x100 = do
      poke p (tag .|. 24)
      poke (p `plusPtr` 1) (fromIntegral n :: Word8)
      pure (p `plusPtr` 2)
  | n < 0x10000 = do
      poke p (tag .|. 25)
      poke (p `plusPtr` 1) (fromIntegral (n `shiftR` 8) :: Word8)
      poke (p `plusPtr` 2) (fromIntegral n :: Word8)
      pure (p `plusPtr` 3)
  | n < 0x100000000 = do
      poke p (tag .|. 26)
      poke (p `plusPtr` 1) (fromIntegral (n `shiftR` 24) :: Word8)
      poke (p `plusPtr` 2) (fromIntegral (n `shiftR` 16) :: Word8)
      poke (p `plusPtr` 3) (fromIntegral (n `shiftR` 8) :: Word8)
      poke (p `plusPtr` 4) (fromIntegral n :: Word8)
      pure (p `plusPtr` 5)
  | otherwise = do
      poke p (tag .|. 27)
      poke (p `plusPtr` 1) (fromIntegral (n `shiftR` 56) :: Word8)
      poke (p `plusPtr` 2) (fromIntegral (n `shiftR` 48) :: Word8)
      poke (p `plusPtr` 3) (fromIntegral (n `shiftR` 40) :: Word8)
      poke (p `plusPtr` 4) (fromIntegral (n `shiftR` 32) :: Word8)
      poke (p `plusPtr` 5) (fromIntegral (n `shiftR` 24) :: Word8)
      poke (p `plusPtr` 6) (fromIntegral (n `shiftR` 16) :: Word8)
      poke (p `plusPtr` 7) (fromIntegral (n `shiftR` 8) :: Word8)
      poke (p `plusPtr` 8) (fromIntegral n :: Word8)
      pure (p `plusPtr` 9)
  where
    tag = major `shiftL` 5

{-# INLINE pokeText #-}
pokeText :: Ptr Word8 -> Text -> IO (Ptr Word8)
pokeText p s = do
  let !len = TF.lengthWord8 s
  p' <- pokeHeadOf p 3 (fromIntegral len)
  TF.unsafeCopyToPtr s p'
  pure (p' `plusPtr` len)

{-# INLINE pokeByte# #-}
pokeByte# :: Word# -> Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)
pokeByte# w# p# s0 = (# writeWord8OffAddr# p# 0# (wordToWord8# w#) s0, plusAddr# p# 1# #)

{-# INLINE pokeLit# #-}
pokeLit# :: Addr# -> Int# -> Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)
pokeLit# src# len# dst# s0 =
  let !s1 = copyAddrToAddrNonOverlapping# src# dst# len# s0
   in (# s1, plusAddr# dst# len# #)

{-# INLINE pokeBS# #-}
pokeBS# :: BS.ByteString -> Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)
pokeBS# (BSI.BS (ForeignPtr addr# fpc) (I# len#)) dst# s0 =
  keepAlive# fpc s0 (\s1 -> (# copyAddrToAddrNonOverlapping# addr# dst# len# s1, plusAddr# dst# len# #))

{-# INLINE pokeHeadOf# #-}
pokeHeadOf# :: Word# -> Word# -> Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)
pokeHeadOf# major# n# p# s0
  | isTrue# (n# `ltWord#` 24##) =
      (# writeWord8OffAddr# p# 0# (wordToWord8# (tag# `or#` n#)) s0, plusAddr# p# 1# #)
  | isTrue# (n# `ltWord#` 0x100##) =
      let !s1 = writeWord8OffAddr# p# 0# (wordToWord8# (tag# `or#` 24##)) s0
          !s2 = writeWord8OffAddr# p# 1# (wordToWord8# n#) s1
       in (# s2, plusAddr# p# 2# #)
  | isTrue# (n# `ltWord#` 0x10000##) =
      let !s1 = writeWord8OffAddr# p# 0# (wordToWord8# (tag# `or#` 25##)) s0
          !s2 = writeWord8OffAddr# p# 1# (wordToWord8# (n# `uncheckedShiftRL#` 8#)) s1
          !s3 = writeWord8OffAddr# p# 2# (wordToWord8# n#) s2
       in (# s3, plusAddr# p# 3# #)
  | isTrue# (n# `ltWord#` 0x100000000##) =
      let !s1 = writeWord8OffAddr# p# 0# (wordToWord8# (tag# `or#` 26##)) s0
          !s2 = writeWord8OffAddr# p# 1# (wordToWord8# (n# `uncheckedShiftRL#` 24#)) s1
          !s3 = writeWord8OffAddr# p# 2# (wordToWord8# (n# `uncheckedShiftRL#` 16#)) s2
          !s4 = writeWord8OffAddr# p# 3# (wordToWord8# (n# `uncheckedShiftRL#` 8#)) s3
          !s5 = writeWord8OffAddr# p# 4# (wordToWord8# n#) s4
       in (# s5, plusAddr# p# 5# #)
  | otherwise =
      let !s1 = writeWord8OffAddr# p# 0# (wordToWord8# (tag# `or#` 27##)) s0
          !s2 = writeWord8OffAddr# p# 1# (wordToWord8# (n# `uncheckedShiftRL#` 56#)) s1
          !s3 = writeWord8OffAddr# p# 2# (wordToWord8# (n# `uncheckedShiftRL#` 48#)) s2
          !s4 = writeWord8OffAddr# p# 3# (wordToWord8# (n# `uncheckedShiftRL#` 40#)) s3
          !s5 = writeWord8OffAddr# p# 4# (wordToWord8# (n# `uncheckedShiftRL#` 32#)) s4
          !s6 = writeWord8OffAddr# p# 5# (wordToWord8# (n# `uncheckedShiftRL#` 24#)) s5
          !s7 = writeWord8OffAddr# p# 6# (wordToWord8# (n# `uncheckedShiftRL#` 16#)) s6
          !s8 = writeWord8OffAddr# p# 7# (wordToWord8# (n# `uncheckedShiftRL#` 8#)) s7
          !s9 = writeWord8OffAddr# p# 8# (wordToWord8# n#) s8
       in (# s9, plusAddr# p# 9# #)
  where
    tag# = major# `uncheckedShiftL#` 5#

{-# INLINE pokeInt# #-}
pokeInt# :: Int# -> Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)
pokeInt# n# p# s0
  | isTrue# (n# >=# 0#) = pokeHeadOf# 0## (int2Word# n#) p# s0
  | otherwise = pokeHeadOf# 1## (int2Word# (-1# -# n#)) p# s0

{-# INLINE pokeText# #-}
pokeText# :: Text -> Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)
pokeText# (Text (ByteArray ba#) (I# off#) (I# len#)) dst0# s0 =
  let !(# s1, dst1# #) = pokeHeadOf# 3## (int2Word# len#) dst0# s0
      !s2 = copyByteArrayToAddr# ba# off# dst1# len# s1
   in (# s2, plusAddr# dst1# len# #)

{-# INLINE pokePos# #-}
pokePos# :: Pos# -> Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)
pokePos# (# o#, l#, c# #) p0 s0 =
  let !(# s1, p1 #) = pokeByte# 0xa3## p0 s0
      !(# s2, p2 #) = pokeLit# "\102offset"# 7# p1 s1
      !(# s3, p3 #) = pokeInt# o# p2 s2
      !(# s4, p4 #) = pokeLit# "\100line"# 5# p3 s3
      !(# s5, p5 #) = pokeInt# l# p4 s4
      !(# s6, p6 #) = pokeLit# "\102column"# 7# p5 s5
   in pokeInt# c# p6 s6

{-# INLINE pokeRange# #-}
pokeRange# :: Pos# -> Pos# -> Addr# -> State# RealWorld -> (# State# RealWorld, Addr# #)
pokeRange# sPos# ePos# p0 s0 =
  let !(# s1, p1 #) = pokeByte# 0xa2## p0 s0
      !(# s2, p2 #) = pokeLit# "\101start"# 6# p1 s1
      !(# s3, p3 #) = pokePos# sPos# p2 s2
      !(# s4, p4 #) = pokeLit# "\99end"# 4# p3 s3
   in pokePos# ePos# p4 s4

{-# INLINE pokeRange #-}
pokeRange :: Ptr Word8 -> Pos -> Pos -> IO (Ptr Word8)
pokeRange (Ptr p0) (Pos (I# so#) (I# sl#) (I# sc#)) (Pos (I# eo#) (I# el#) (I# ec#)) =
  IO (\s0 -> case pokeRange# (# so#, sl#, sc# #) (# eo#, el#, ec# #) p0 s0 of (# s1, p1 #) -> (# s1, Ptr p1 #))

cborTextLitBS :: BS.ByteString -> BS.ByteString
cborTextLitBS bs =
  let !hdr = BL.toStrict (B.toLazyByteString (headOf 3 (fromIntegral (BS.length bs))))
   in hdr <> bs

cborTextLit :: BS.ByteString -> B.Builder
cborTextLit = B.byteString . cborTextLitBS

map2, map3, map5, cborNull :: B.Builder
map2 = B.word8 0xa2
map3 = B.word8 0xa3
map5 = B.word8 0xa5
cborNull = B.word8 0xf6

keyCstBS, keyAstBS, keyErrorsBS :: BS.ByteString
keyCstBS = cborTextLitBS "cst"
keyAstBS = cborTextLitBS "ast"
keyErrorsBS = cborTextLitBS "errors"

keyCst, keyAst, keyErrors :: B.Builder
keyCst = B.byteString keyCstBS
keyAst = B.byteString keyAstBS
keyErrors = B.byteString keyErrorsBS

keyTypeBS, keyKindBS, keyLabelBS, keyRangeBS, keyChildrenBS, keyTextBS :: BS.ByteString
keyTypeBS = cborTextLitBS "type"
keyKindBS = cborTextLitBS "kind"
keyLabelBS = cborTextLitBS "label"
keyRangeBS = cborTextLitBS "range"
keyChildrenBS = cborTextLitBS "children"
keyTextBS = cborTextLitBS "text"

keyType, keyKind, keyLabel, keyRange, keyText :: B.Builder
keyType = B.byteString keyTypeBS
keyKind = B.byteString keyKindBS
keyLabel = B.byteString keyLabelBS
keyRange = B.byteString keyRangeBS
keyText = B.byteString keyTextBS

keyStartBS, keyEndBS, keyOffsetBS, keyLineBS, keyColumnBS :: BS.ByteString
keyStartBS = cborTextLitBS "start"
keyEndBS = cborTextLitBS "end"
keyOffsetBS = cborTextLitBS "offset"
keyLineBS = cborTextLitBS "line"
keyColumnBS = cborTextLitBS "column"

keyStart, keyEnd, keyOffset, keyLine, keyColumn :: B.Builder
keyStart = B.byteString keyStartBS
keyEnd = B.byteString keyEndBS
keyOffset = B.byteString keyOffsetBS
keyLine = B.byteString keyLineBS
keyColumn = B.byteString keyColumnBS

keyMessage, keyExpected, keyRendered :: B.Builder
keyMessage = cborTextLit "message"
keyExpected = cborTextLit "expected"
keyRendered = cborTextLit "rendered"

valRuleBS, valErrorBS, valTokenBS :: BS.ByteString
valRuleBS = cborTextLitBS "rule"
valErrorBS = cborTextLitBS "error"
valTokenBS = cborTextLitBS "token"

valName, valLiteral, valClass, valAny, valEnd :: B.Builder
valName = cborTextLit "name"
valLiteral = cborTextLit "literal"
valClass = cborTextLit "class"
valAny = cborTextLit "any"
valEnd = cborTextLit "end"
