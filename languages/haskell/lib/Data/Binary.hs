-- Made from src/Data/Binary.hs of binary 0.8.9.3 by
-- scripts/import-binary.sh and scripts/binary.patch (ADR 0207). Do not edit.
--
-- Copyright   : Lennart Kolmodin
-- License     :  BSD3 (see NOTICE)

{-# LANGUAGE Trustworthy #-}

module Data.Binary (

      Binary(..)

    , GBinaryGet(..)
    , GBinaryPut(..)

    , Get
    , Put

    , putWord8
    , getWord8

    , encode
    , decode
    , decodeOrFail

    , encodeFile
    , decodeFile
    , decodeFileOrFail

    , module Data.Word

    ) where

import Data.Word

import Data.Binary.Class
import Data.Binary.Put
import Data.Binary.Get

import qualified Data.ByteString as B ( hGetSome, hPut, length )
import Data.ByteString.Lazy (ByteString)
import qualified Data.ByteString.Lazy as L
import qualified Data.ByteString.Lazy.Internal as L ( defaultChunkSize )
import System.IO ( withBinaryFile, IOMode(ReadMode, WriteMode) )

encode :: Binary a => a -> ByteString
encode = runPut . put
{-# INLINE encode #-}

decode :: Binary a => ByteString -> a
decode = runGet get

decodeOrFail :: Binary a => L.ByteString
             -> Either (L.ByteString, ByteOffset, String)
                       (L.ByteString, ByteOffset, a)
decodeOrFail = runGetOrFail get

encodeFile :: Binary a => FilePath -> a -> IO ()
encodeFile f v = withBinaryFile f WriteMode $ \h -> mapM_ (B.hPut h) (L.toChunks (encode v))

decodeFile :: Binary a => FilePath -> IO a
decodeFile f = do
  result <- decodeFileOrFail f
  case result of
    Right x -> return x
    Left (_,str) -> error str

decodeFileOrFail :: Binary a => FilePath -> IO (Either (ByteOffset, String) a)
decodeFileOrFail f =
  withBinaryFile f ReadMode $ \h -> do
    feed (runGetIncremental get) h
  where
    feed (Done _ _ x) _ = return (Right x)
    feed (Fail _ pos str) _ = return (Left (pos, str))
    feed (Partial k) h = do
      chunk <- B.hGetSome h L.defaultChunkSize
      case B.length chunk of
        0 -> feed (k Nothing) h
        _ -> feed (k (Just chunk)) h
