{-# LANGUAGE OverloadedStrings #-}
module Main where
import qualified Data.Text as T
import qualified Data.Text.Lazy as L
import qualified Data.ByteString as B
import qualified Data.ByteString.Lazy as BL
import qualified Data.ByteString.Builder as BB
import Data.Text.Encoding
import qualified Data.Text.Lazy.Encoding as LE
import Data.Text.Encoding.Error
import Data.Text.Unsafe
import Data.Text.Internal (mul, showText)
import Control.Exception
import Data.List (foldl')
import Data.Word

err :: Show a => a -> IO ()
err x = do
  r <- try (evaluate (length (show x)))
  case r of
    Left e -> putStrLn (unwords (take 1 (lines (show (e :: SomeException)))))
    Right n -> putStrLn ("no error " ++ show n)

edges :: [Word8]
edges = [0x41, 0x80, 0x8F, 0x90, 0x9F, 0xA0, 0xBF, 0xC0, 0xC2, 0xDF, 0xE0, 0xE1, 0xED, 0xEF, 0xF0, 0xF1, 0xF4, 0xF5]

mark :: OnDecodeError
mark m b = Just (maybe '?' (toEnum . (+ 256) . fromIntegral) b)

hash :: String -> Int
hash = foldl' (\h c -> (h * 31 + fromEnum c) `mod` 1000000007) 7

chunks :: (B.ByteString -> Decoding) -> [B.ByteString] -> [(T.Text, B.ByteString)]
chunks _ [] = []
chunks f (b : bs) = case f b of Some t rest g -> (t, rest) : chunks g bs

main :: IO ()
main = do
  let bytes = [B.pack bs | n <- [1 .. 3 :: Int], bs <- mapM (const edges) [1 .. n]]
      long = [B.pack ([0x41] ++ bs ++ [0x42]) | a <- edges, b <- edges, let bs = [0xF0, a, b, 0x80, 0xE2, 0x82]]
      all' = bytes ++ long
  print (hash (concatMap (T.unpack . decodeUtf8With mark) all'))
  print (hash (concatMap (T.unpack . decodeUtf8Lenient) all'), hash (concatMap (show . decodeUtf8') all'))
  print (hash (concatMap (show . validateUtf8Chunk) all'))
  print (hash (concatMap (\b -> concatMap (\k -> show (chunks (streamDecodeUtf8With mark) [B.take k b, B.empty, B.drop k b])) [0 .. B.length b]) long))
  print (hash (concatMap (\b -> concatMap (\k -> show (L.toChunks (LE.decodeUtf8With mark (BL.fromChunks [B.take k b, B.drop k b])))) [0 .. B.length b]) long))
  print (hash (concatMap (\b -> concatMap (\k -> show (LE.decodeUtf8' (BL.fromChunks [B.take k b, B.drop k b]))) [0 .. B.length b]) long))
  let t = "a\233\12354\128512" :: T.Text
      lt = L.fromChunks ["a\233", "\12354", "\128512z"]
      u16 = [0x00, 0x41, 0xD8, 0xDC, 0xDB, 0xDF]
      us = [B.pack bs | n <- [0 .. 5 :: Int], bs <- mapM (const (if n > 3 then [0x41, 0xD8, 0xDC] else u16)) [1 .. n]]
  print (map B.unpack [encodeUtf8 t, encodeUtf16LE t, encodeUtf16BE t, encodeUtf32LE t, encodeUtf32BE t])
  print (map BL.unpack [LE.encodeUtf8 lt, LE.encodeUtf16LE lt, LE.encodeUtf16BE lt, LE.encodeUtf32LE lt, LE.encodeUtf32BE lt])
  print (map (T.length . fst) [(decodeUtf16LE (encodeUtf16LE t), ()), (decodeUtf16BE (encodeUtf16BE t), ()), (decodeUtf32LE (encodeUtf32LE t), ()), (decodeUtf32BE (encodeUtf32BE t), ())])
  print [hash (concatMap (T.unpack . f mark) us) | f <- [decodeUtf16LEWith, decodeUtf16BEWith, decodeUtf32LEWith, decodeUtf32BEWith]]
  print [hash (concatMap (L.unpack . f mark . BL.fromStrict) us) | f <- [LE.decodeUtf16LEWith, LE.decodeUtf16BEWith, LE.decodeUtf32LEWith, LE.decodeUtf32BEWith]]
  print (decodeLatin1 "a\200", decodeASCIIPrefix "ab\200c", (decodeASCII' "ab", decodeASCII' "\200"))
  print (LE.decodeLatin1 "a\200", LE.decodeASCII "ab", decodeASCII "ab")
  print (BB.toLazyByteString (encodeUtf8Builder t), BB.toLazyByteString (LE.encodeUtf8Builder lt))
  err (decodeASCII "ab\200"); err (decodeUtf8 "a\xFF"); err (LE.decodeUtf8 "a\xFF"); err (decodeUtf8 "\xE3\x81")
  err (decodeUtf16LE "a"); err (decodeUtf32BE "abcd"); err (LE.decodeUtf16LE "a"); err (LE.decodeUtf32BE "abcde")
  err (strictEncode "x" (Just 'a')); err (strictEncode "x" Nothing); err (mul maxBound 2)
  print (DecodeError "x" (Just 5), DecodeError "x" Nothing == EncodeError "x" Nothing, ignore "" (Just 'a') :: Maybe Int)
  case decodeUtf8Chunk "ab\xE3\x81" of
    (b, r, Just s) -> do
      print (strictBuilderToText b, r, s)
      case decodeUtf8More s "\x82z" of (b', r', s') -> print (strictBuilderToText (b <> b' <> textToStrictBuilder "!"), r', s')
      print (validateUtf8More s "\x82z", validateUtf8More s "z", validateUtf8More s "")
    _ -> return ()
  print (map snd [validateUtf8Chunk (B.pack x) | x <- [[0xC2], [0xE0], [0xE0, 0xA0], [0xED], [0xE1], [0xF0], [0xF1], [0xF4], [0xF4, 0x80], [0xF1, 0x80, 0x80]]])
  print (iter t 1, iter_ t 0, reverseIter t 9)
  print (reverseIter_ t 0, unsafeHead t, unsafeTail t)
  print (lengthWord8 t, takeWord8 3 t, showText (T.drop 1 "abc"))
