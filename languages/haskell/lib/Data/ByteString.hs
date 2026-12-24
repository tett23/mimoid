{-# LANGUAGE CPP #-}
-- Strict byte strings (ADR 0049, ADR 0140, ADR 0198); see Data.ByteString.Internal. A part of
-- a byte string shares its bytes, and `copy` makes one that does not.
module Data.ByteString
  ( ByteString
  , empty
  , pack
  , unpack
  , copy
  , length
  , null
  , tail
  , take
  , drop
  , splitAt
  , isPrefixOf
  , stripPrefix
  , breakSubstring
  , readFile
  , hGetSome
  , hPut
#ifdef MIMOID_FFI
  , packCString
  , packCStringLen
  , useAsCString
  , useAsCStringLen
#endif
  , fromStrict
  , toStrict
  ) where

import Data.ByteString.Lazy (fromStrict, toStrict)
import Prelude hiding (drop, length, null, readFile, splitAt, tail, take)
import Control.Exception (throwIO)
#ifdef MIMOID_FFI
import Data.ByteString.CString (packCString, packCStringLen, useAsCString, useAsCStringLen)
#endif
import Data.ByteString.Internal
import Data.String (IsString (..))
import Data.Word (Word8)
import GHC.Internal.Handle (Handle, handleNumber)
import GHC.Internal.IOError (ioErrFromCode)

prim'bytesNew :: Int -> IO Bytes
prim'bytesGet :: Bytes -> Int -> Int
prim'fileSize :: String -> IO Int
prim'readFileInto :: String -> Bytes -> Int -> IO Int
prim'hGetSomeInto :: Int -> Bytes -> Int -> IO Int
prim'hPutBytes :: Int -> Bytes -> Int -> IO Int

-- A list of Word8 is the same data as the list of its bytes as Ints.
prim'unsafeCoerce :: a -> b

pack :: [Word8] -> ByteString
pack xs = fromBytes (prim'unsafeCoerce xs)

unpack :: ByteString -> [Word8]
unpack b = prim'unsafeCoerce (toBytes b)

copy :: ByteString -> ByteString
copy b = createSlice (length b) (\d -> copySlice d 0 b)

null :: ByteString -> Bool
null b = length b == 0

take :: Int -> ByteString -> ByteString
take n b = slice 0 (max 0 (min n (length b))) b

drop :: Int -> ByteString -> ByteString
drop n b =
  let len = length b
      off = max 0 (min n len)
   in slice off (len - off) b

splitAt :: Int -> ByteString -> (ByteString, ByteString)
splitAt n b = (take n b, drop n b)

isPrefixOf :: ByteString -> ByteString -> Bool
isPrefixOf (BytesSlice p po n) (BytesSlice b bo m) = n <= m && sameBytes p po b bo n

-- Whether `n` bytes of `a` from `i` are those of `b` from `j`.
sameBytes :: Bytes -> Int -> Bytes -> Int -> Int -> Bool
sameBytes a i b j n =
  n <= 0 || (prim'bytesGet a i == prim'bytesGet b j && sameBytes a (i + 1) b (j + 1) (n - 1))

stripPrefix :: ByteString -> ByteString -> Maybe ByteString
stripPrefix p b =
  let n = length p
      m = length b
  in if isPrefixOf p b
       then Just (slice n (m - n) b)
       else Nothing

breakSubstring :: ByteString -> ByteString -> (ByteString, ByteString)
breakSubstring (BytesSlice needle no n) haystack@(BytesSlice hay ho m) =
  if n == 0
    then (empty, haystack)
    else go 0
  where
    go i
      | i + n > m = (haystack, empty)
      | sameBytes needle no hay (ho + i) n = (slice 0 i haystack, slice i (m - i) haystack)
      | otherwise = go (i + 1)

-- The first `got` of the `n` bytes that a read could have filled.
filled :: Bytes -> Int -> Int -> ByteString
filled buf n got = if got < n then copy (BytesSlice buf 0 got) else BytesSlice buf 0 n

readFile :: FilePath -> IO ByteString
readFile path = do
  size <- prim'fileSize path
  if size < 0
    then throwIO (ioErrFromCode "readFile" (Just path) size)
    else if size == 0
      then return empty
      else do
        buf <- prim'bytesNew size
        got <- prim'readFileInto path buf size
        if got < 0
          then throwIO (ioErrFromCode "readFile" (Just path) got)
          else return $! filled buf size got

hGetSome :: Handle -> Int -> IO ByteString
hGetSome h n =
  if n <= 0
    then return empty
    else do
      buf <- prim'bytesNew n
      got <- prim'hGetSomeInto (handleNumber h) buf n
      if got < 0
        then throwIO (ioErrFromCode "hGetSome" Nothing got)
        else if got == 0
          then return empty
          else return $! filled buf n got

hPut :: Handle -> ByteString -> IO ()
hPut h bs@(BytesSlice b o len)
  | len == 0 = return ()
  | o /= 0 = hPut h (copy bs)
  | otherwise = do
      rc <- prim'hPutBytes (handleNumber h) b len
      if rc < 0
        then throwIO (ioErrFromCode "hPut" Nothing rc)
        else return ()

instance Eq ByteString where
  BytesSlice a ao an == BytesSlice b bo bn = an == bn && sameBytes a ao b bo an

instance Ord ByteString where
  compare a b = compare (unpack a) (unpack b)

instance Show ByteString where
  showsPrec d b = showsPrec d (map prim'chr (toBytes b))

instance Semigroup ByteString where
  a <> b =
    let la = length a
        lb = length b
     in if la == 0
          then b
          else if lb == 0
            then a
            else createSlice (la + lb) (\d -> copySlice d 0 a >> copySlice d la b)

instance Monoid ByteString where
  mempty = empty

instance IsString ByteString where
  fromString s = fromBytes (map prim'ord s)

tail :: ByteString -> ByteString
tail b =
  let n = length b
  in if n <= 0
       then error "Data.ByteString.tail: empty ByteString"
       else slice 1 (n - 1) b
