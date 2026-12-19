-- Strict byte strings (ADR 0049, ADR 0140); see Data.ByteString.Internal. `take` and
-- `stripPrefix` copy the bytes they return.
module Data.ByteString
  ( ByteString
  , empty
  , pack
  , unpack
  , length
  , take
  , drop
  , stripPrefix
  , readFile
  , hGetSome
  , hPut
  ) where

import Prelude hiding (drop, length, take)
import Control.Exception (IOErrorType (..), IOException (..), throwIO)
import Data.ByteString.Internal
import Data.String (IsString (..))
import Data.Word (Word8)
import System.IO (Handle (..))

prim'bytesNew :: Int -> IO ByteString
prim'fileSize :: String -> IO Int
prim'readFileInto :: String -> ByteString -> Int -> IO Int
prim'hGetSomeInto :: Int -> ByteString -> Int -> IO Int
prim'hPutBytes :: Int -> ByteString -> Int -> IO Int

empty :: ByteString
empty = pack []

pack :: [Word8] -> ByteString
pack xs = fromBytes xs

unpack :: ByteString -> [Word8]
unpack b = toBytes b

take :: Int -> ByteString -> ByteString
take n b = slice 0 (max 0 (min n (length b))) b

drop :: Int -> ByteString -> ByteString
drop n b =
  let len = length b
      off = max 0 (min n len)
   in slice off (len - off) b

stripPrefix :: ByteString -> ByteString -> Maybe ByteString
stripPrefix p b =
  let n = length p
      m = length b
  in if n <= m && samePrefix 0
       then Just (slice n (m - n) b)
       else Nothing
  where
    samePrefix i = i >= length p || (unsafeIndex p i == unsafeIndex b i && samePrefix (i + 1))

slice :: Int -> Int -> ByteString -> ByteString
slice from n b = unsafeCreate n (\d -> copyBytes d 0 b from n)

handleFd :: Handle -> Int
handleFd Stdin = 0
handleFd Stdout = 1
handleFd Stderr = 2

ioErrFromCode :: String -> Maybe String -> Int -> IOException
ioErrFromCode loc mpath rc =
  if rc == (-1)
    then IOException DoesNotExistError loc "does not exist" mpath
    else if rc == (-2)
      then IOException PermissionError loc "permission denied" mpath
      else IOException UnsupportedOperation loc "unsupported operation" mpath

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
          else if got < size
            then return (take got buf)
            else return buf

hGetSome :: Handle -> Int -> IO ByteString
hGetSome h n =
  if n <= 0
    then return empty
    else do
      buf <- prim'bytesNew n
      got <- prim'hGetSomeInto (handleFd h) buf n
      if got < 0
        then throwIO (ioErrFromCode "hGetSome" Nothing got)
        else if got == 0
          then return empty
          else if got < n
            then return (take got buf)
            else return buf

hPut :: Handle -> ByteString -> IO ()
hPut h bs =
  let len = length bs
   in if len == 0
        then return ()
        else do
          rc <- prim'hPutBytes (handleFd h) bs len
          if rc < 0
            then throwIO (ioErrFromCode "hPut" Nothing rc)
            else return ()

instance Eq ByteString where
  a == b = length a == length b && unpack a == unpack b

instance Ord ByteString where
  compare a b = compare (unpack a) (unpack b)

instance Show ByteString where
  showsPrec d b = showsPrec d (map prim'chr (unpack b))

instance Semigroup ByteString where
  a <> b =
    let la = length a
        lb = length b
     in if la == 0
          then b
          else if lb == 0
            then a
            else unsafeCreate (la + lb) (\d -> copyBytes d 0 a 0 la >> copyBytes d la b 0 lb)

instance Monoid ByteString where
  mempty = empty

instance IsString ByteString where
  fromString s = fromBytes (map prim'ord s)
