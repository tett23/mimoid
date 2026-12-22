-- Foreign.C.String (ADR 0184). A `CString` is in UTF-8, as with GHC in a UTF-8 locale. A byte
-- that is not UTF-8 becomes a character from U+DC80 to U+DCFF, and back.
module Foreign.C.String
  ( CString
  , CStringLen
  , newCString
  , newCStringLen
  , peekCString
  , peekCStringLen
  , withCString
  , withCStringLen
  , castCharToCChar
  , castCCharToChar
  , CWString
  , CWStringLen
  , newCWString
  , peekCWString
  , peekCWStringLen
  , withCWString
  , withCWStringLen
  ) where

import Data.Word (Word8)
import Foreign.C.Types (CChar, CWchar)
import Foreign.Marshal.Array
  ( newArray
  , newArray0
  , peekArray
  , peekArray0
  , withArray0
  , withArrayLen
  )
import Foreign.Ptr (Ptr, castPtr)

type CString = Ptr CChar
type CStringLen = (Ptr CChar, Int)
type CWString = Ptr CWchar
type CWStringLen = (Ptr CWchar, Int)

newCString :: String -> IO CString
newCString s = fmap castPtr (newArray0 0 (encode s))

newCStringLen :: String -> IO CStringLen
newCStringLen s =
  let bs = encode s
   in newArray bs >>= \p -> pure (castPtr p, length bs)

peekCString :: CString -> IO String
peekCString p = fmap decode (peekArray0 0 (castPtr p))

peekCStringLen :: CStringLen -> IO String
peekCStringLen (p, n) = fmap decode (peekArray n (castPtr p))

withCString :: String -> (CString -> IO a) -> IO a
withCString s f = withArray0 0 (encode s) (\p -> f (castPtr p))

withCStringLen :: String -> (CStringLen -> IO a) -> IO a
withCStringLen s f = withArrayLen (encode s) (\n p -> f (castPtr p, n))

castCharToCChar :: Char -> CChar
castCharToCChar c = fromIntegral (fromEnum c)

castCCharToChar :: CChar -> Char
castCCharToChar c = toEnum (fromIntegral c `mod` 256)

newCWString :: String -> IO CWString
newCWString s = newArray0 0 (wide s)

peekCWString :: CWString -> IO String
peekCWString p = fmap narrow (peekArray0 0 p)

peekCWStringLen :: CWStringLen -> IO String
peekCWStringLen (p, n) = fmap narrow (peekArray n p)

withCWString :: String -> (CWString -> IO a) -> IO a
withCWString s f = withArray0 0 (wide s) f

withCWStringLen :: String -> (CWStringLen -> IO a) -> IO a
withCWStringLen s f = withArrayLen (wide s) (\n p -> f (p, n))

-- `wchar_t` has 32 bits on macOS and Linux.
wide :: String -> [CWchar]
wide = map (\c -> fromIntegral (fromEnum c))

narrow :: [CWchar] -> String
narrow = map (\w -> toEnum (fromIntegral w))

encode :: String -> [Word8]
encode = concatMap (map fromIntegral . utf8 . fromEnum)

utf8 :: Int -> [Int]
utf8 c
  | c < 128 = [c]
  | c >= 0xDC80 && c <= 0xDCFF = [c - 0xDC00]
  | c < 0x800 = [0xC0 + c `quot` 64, tailByte c]
  | c < 0x10000 = [0xE0 + c `quot` 4096, tailByte (c `quot` 64), tailByte c]
  | otherwise = [0xF0 + c `quot` 262144, tailByte (c `quot` 4096), tailByte (c `quot` 64), tailByte c]

tailByte :: Int -> Int
tailByte c = 0x80 + c `rem` 64

decode :: [Word8] -> String
decode = go . map fromIntegral
  where
    go :: [Int] -> String
    go [] = []
    go (b : bs)
      | b < 0x80 = toEnum b : go bs
      | b >= 0xC2 && b < 0xE0 = multi 1 (b - 0xC0) 0x80 b bs
      | b >= 0xE0 && b < 0xF0 = multi 2 (b - 0xE0) 0x800 b bs
      | b >= 0xF0 && b < 0xF5 = multi 3 (b - 0xF0) 0x10000 b bs
      | otherwise = bad b bs
    bad b bs = toEnum (0xDC00 + b) : go bs
    -- `n` more bytes, for a character that is at least `least`.
    multi :: Int -> Int -> Int -> Int -> [Int] -> String
    multi n acc least b bs =
      let ts = take n bs
          c = foldl (\a t -> a * 64 + (t - 0x80)) acc ts
          ok = length ts == n && all (\t -> t >= 0x80 && t < 0xC0) ts
          valid = c >= least && c < 0x110000 && not (c >= 0xD800 && c < 0xE000)
       in if ok && valid then toEnum c : go (drop n bs) else bad b bs
