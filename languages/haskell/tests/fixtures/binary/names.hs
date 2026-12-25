-- The public functions of the modules of ADR 0207, with their types in GHC 9.10.3.
module Main (main) where

import Data.Binary (Binary, Get, Put)
import Data.Binary.Get (ByteOffset, Decoder)
import Data.Binary.Put (PutM)
import qualified Data.ByteString as S
import Data.ByteString.Builder (Builder)
import Data.ByteString.Lazy (ByteString, LazyByteString)
import Data.ByteString.Short (ShortByteString)
import Data.Int
import Data.Word
import qualified Data.Binary
import qualified Data.Binary.Builder
import qualified Data.Binary.Get
import qualified Data.Binary.Put

n1 :: Binary a => ByteString -> a
n1 = Data.Binary.decode

n2 :: Binary a => FilePath -> IO a
n2 = Data.Binary.decodeFile

n3 :: Binary a => FilePath -> IO (Either (ByteOffset, String) a)
n3 = Data.Binary.decodeFileOrFail

n4 :: Binary a => ByteString -> Either (ByteString, ByteOffset, String) (ByteString, ByteOffset, a)
n4 = Data.Binary.decodeOrFail

n5 :: Binary a => a -> ByteString
n5 = Data.Binary.encode

n6 :: Binary a => FilePath -> a -> IO ()
n6 = Data.Binary.encodeFile

n7 :: Get Word8
n7 = Data.Binary.getWord8

n8 :: Word8 -> Put
n8 = Data.Binary.putWord8

n9 :: Builder -> Builder -> Builder
n9 = Data.Binary.Builder.append

n10 :: Builder
n10 = Data.Binary.Builder.empty

n11 :: S.ByteString -> Builder
n11 = Data.Binary.Builder.fromByteString

n12 :: ByteString -> Builder
n12 = Data.Binary.Builder.fromLazyByteString

n13 :: ShortByteString -> Builder
n13 = Data.Binary.Builder.fromShortByteString

n14 :: Char -> Builder
n14 = Data.Binary.Builder.putCharUtf8

n15 :: Int16 -> Builder
n15 = Data.Binary.Builder.putInt16be

n16 :: Int16 -> Builder
n16 = Data.Binary.Builder.putInt16host

n17 :: Int16 -> Builder
n17 = Data.Binary.Builder.putInt16le

n18 :: Int32 -> Builder
n18 = Data.Binary.Builder.putInt32be

n19 :: Int32 -> Builder
n19 = Data.Binary.Builder.putInt32host

n20 :: Int32 -> Builder
n20 = Data.Binary.Builder.putInt32le

n21 :: Int64 -> Builder
n21 = Data.Binary.Builder.putInt64be

n22 :: Int64 -> Builder
n22 = Data.Binary.Builder.putInt64host

n23 :: Int64 -> Builder
n23 = Data.Binary.Builder.putInt64le

n24 :: Int -> Builder
n24 = Data.Binary.Builder.putInthost

n25 :: String -> Builder
n25 = Data.Binary.Builder.putStringUtf8

n26 :: Word16 -> Builder
n26 = Data.Binary.Builder.putWord16be

n27 :: Word16 -> Builder
n27 = Data.Binary.Builder.putWord16host

n28 :: Word16 -> Builder
n28 = Data.Binary.Builder.putWord16le

n29 :: Word32 -> Builder
n29 = Data.Binary.Builder.putWord32be

n30 :: Word32 -> Builder
n30 = Data.Binary.Builder.putWord32host

n31 :: Word32 -> Builder
n31 = Data.Binary.Builder.putWord32le

n32 :: Word64 -> Builder
n32 = Data.Binary.Builder.putWord64be

n33 :: Word64 -> Builder
n33 = Data.Binary.Builder.putWord64host

n34 :: Word64 -> Builder
n34 = Data.Binary.Builder.putWord64le

n35 :: Word -> Builder
n35 = Data.Binary.Builder.putWordhost

n36 :: Word8 -> Builder
n36 = Data.Binary.Builder.singleton

n37 :: Builder
n37 = Data.Binary.Builder.flush

n38 :: Builder -> LazyByteString
n38 = Data.Binary.Builder.toLazyByteString

n39 :: Get Double
n39 = Data.Binary.Get.getDoublebe

n40 :: Get Double
n40 = Data.Binary.Get.getDoublehost

n41 :: Get Double
n41 = Data.Binary.Get.getDoublele

n42 :: Get Float
n42 = Data.Binary.Get.getFloatbe

n43 :: Get Float
n43 = Data.Binary.Get.getFloathost

n44 :: Get Float
n44 = Data.Binary.Get.getFloatle

n45 :: Get Int16
n45 = Data.Binary.Get.getInt16be

n46 :: Get Int16
n46 = Data.Binary.Get.getInt16host

n47 :: Get Int16
n47 = Data.Binary.Get.getInt16le

n48 :: Get Int32
n48 = Data.Binary.Get.getInt32be

n49 :: Get Int32
n49 = Data.Binary.Get.getInt32host

n50 :: Get Int32
n50 = Data.Binary.Get.getInt32le

n51 :: Get Int64
n51 = Data.Binary.Get.getInt64be

n52 :: Get Int64
n52 = Data.Binary.Get.getInt64host

n53 :: Get Int64
n53 = Data.Binary.Get.getInt64le

n54 :: Get Int8
n54 = Data.Binary.Get.getInt8

n55 :: Get Int
n55 = Data.Binary.Get.getInthost

n56 :: Int64 -> Get ByteString
n56 = Data.Binary.Get.getLazyByteString

n57 :: Get ByteString
n57 = Data.Binary.Get.getLazyByteStringNul

n58 :: Get ByteString
n58 = Data.Binary.Get.getRemainingLazyByteString

n59 :: Get Word16
n59 = Data.Binary.Get.getWord16be

n60 :: Get Word16
n60 = Data.Binary.Get.getWord16host

n61 :: Get Word16
n61 = Data.Binary.Get.getWord16le

n62 :: Get Word32
n62 = Data.Binary.Get.getWord32be

n63 :: Get Word32
n63 = Data.Binary.Get.getWord32host

n64 :: Get Word32
n64 = Data.Binary.Get.getWord32le

n65 :: Get Word64
n65 = Data.Binary.Get.getWord64be

n66 :: Get Word64
n66 = Data.Binary.Get.getWord64host

n67 :: Get Word64
n67 = Data.Binary.Get.getWord64le

n68 :: Get Word8
n68 = Data.Binary.Get.getWord8

n69 :: Get Word
n69 = Data.Binary.Get.getWordhost

n70 :: Decoder a -> S.ByteString -> Decoder a
n70 = Data.Binary.Get.pushChunk

n71 :: Decoder a -> ByteString -> Decoder a
n71 = Data.Binary.Get.pushChunks

n72 :: Decoder a -> Decoder a
n72 = Data.Binary.Get.pushEndOfInput

n73 :: Get a -> ByteString -> a
n73 = Data.Binary.Get.runGet

n74 :: Get a -> Decoder a
n74 = Data.Binary.Get.runGetIncremental

n75 :: Get a -> ByteString -> Either (ByteString, ByteOffset, String) (ByteString, ByteOffset, a)
n75 = Data.Binary.Get.runGetOrFail

n76 :: Get a -> ByteString -> ByteOffset -> (a, ByteString, ByteOffset)
n76 = Data.Binary.Get.runGetState

n77 :: Int -> Get ()
n77 = Data.Binary.Get.skip

n78 :: Get Int64
n78 = Data.Binary.Get.bytesRead

n79 :: Int -> Get S.ByteString
n79 = Data.Binary.Get.getByteString

n80 :: Int -> Get S.ByteString
n80 = Data.Binary.Get.getBytes

n81 :: Get Bool
n81 = Data.Binary.Get.isEmpty

n82 :: Int -> Get a -> Get a
n82 = Data.Binary.Get.isolate

n83 :: String -> Get a -> Get a
n83 = Data.Binary.Get.label

n84 :: Get a -> Get a
n84 = Data.Binary.Get.lookAhead

n85 :: Get (Either a b) -> Get (Either a b)
n85 = Data.Binary.Get.lookAheadE

n86 :: Get (Maybe a) -> Get (Maybe a)
n86 = Data.Binary.Get.lookAheadM

n87 :: Get Int64
n87 = Data.Binary.Get.remaining

n88 :: PutM a -> Builder
n88 = Data.Binary.Put.execPut

n89 :: Put
n89 = Data.Binary.Put.flush

n90 :: Builder -> Put
n90 = Data.Binary.Put.putBuilder

n91 :: S.ByteString -> Put
n91 = Data.Binary.Put.putByteString

n92 :: Char -> Put
n92 = Data.Binary.Put.putCharUtf8

n93 :: Double -> Put
n93 = Data.Binary.Put.putDoublebe

n94 :: Double -> Put
n94 = Data.Binary.Put.putDoublehost

n95 :: Double -> Put
n95 = Data.Binary.Put.putDoublele

n96 :: Float -> Put
n96 = Data.Binary.Put.putFloatbe

n97 :: Float -> Put
n97 = Data.Binary.Put.putFloathost

n98 :: Float -> Put
n98 = Data.Binary.Put.putFloatle

n99 :: Int16 -> Put
n99 = Data.Binary.Put.putInt16be

n100 :: Int16 -> Put
n100 = Data.Binary.Put.putInt16host

n101 :: Int16 -> Put
n101 = Data.Binary.Put.putInt16le

n102 :: Int32 -> Put
n102 = Data.Binary.Put.putInt32be

n103 :: Int32 -> Put
n103 = Data.Binary.Put.putInt32host

n104 :: Int32 -> Put
n104 = Data.Binary.Put.putInt32le

n105 :: Int64 -> Put
n105 = Data.Binary.Put.putInt64be

n106 :: Int64 -> Put
n106 = Data.Binary.Put.putInt64host

n107 :: Int64 -> Put
n107 = Data.Binary.Put.putInt64le

n108 :: Int8 -> Put
n108 = Data.Binary.Put.putInt8

n109 :: Int -> Put
n109 = Data.Binary.Put.putInthost

n110 :: ByteString -> Put
n110 = Data.Binary.Put.putLazyByteString

n111 :: ShortByteString -> Put
n111 = Data.Binary.Put.putShortByteString

n112 :: String -> Put
n112 = Data.Binary.Put.putStringUtf8

n113 :: Word16 -> Put
n113 = Data.Binary.Put.putWord16be

n114 :: Word16 -> Put
n114 = Data.Binary.Put.putWord16host

n115 :: Word16 -> Put
n115 = Data.Binary.Put.putWord16le

n116 :: Word32 -> Put
n116 = Data.Binary.Put.putWord32be

n117 :: Word32 -> Put
n117 = Data.Binary.Put.putWord32host

n118 :: Word32 -> Put
n118 = Data.Binary.Put.putWord32le

n119 :: Word64 -> Put
n119 = Data.Binary.Put.putWord64be

n120 :: Word64 -> Put
n120 = Data.Binary.Put.putWord64host

n121 :: Word64 -> Put
n121 = Data.Binary.Put.putWord64le

n122 :: Word8 -> Put
n122 = Data.Binary.Put.putWord8

n123 :: Word -> Put
n123 = Data.Binary.Put.putWordhost

n124 :: Put -> ByteString
n124 = Data.Binary.Put.runPut

n125 :: PutM a -> (a, ByteString)
n125 = Data.Binary.Put.runPutM

main :: IO ()
main = putStrLn "ok"
