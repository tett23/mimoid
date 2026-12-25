-- The errors of decoding text, and what to do about them (ADR 0049, ADR 0198), as in text
-- 2.1.3.
module Data.Text.Encoding.Error
  ( UnicodeException (..)
  , OnError
  , OnDecodeError
  , OnEncodeError
  , lenientDecode
  , strictDecode
  , strictEncode
  , ignore
  , replace
  ) where

import GHC.Internal.Exception (Exception, throw)
import Data.Word (Word8)

type OnError a b = String -> Maybe a -> Maybe b

type OnDecodeError = OnError Word8 Char

type OnEncodeError = OnError Char Word8

data UnicodeException
  = DecodeError String (Maybe Word8)
  | EncodeError String (Maybe Char)
  deriving (Eq)

instance Show UnicodeException where
  show e = case e of
    DecodeError msg Nothing -> "Cannot decode input: " ++ msg
    DecodeError msg (Just b) -> "Cannot decode byte '\\x" ++ hex (fromIntegral b) ++ "': " ++ msg
    EncodeError msg Nothing -> "Cannot encode input: " ++ msg
    EncodeError msg (Just c) -> "Cannot encode character '\\x" ++ hex (prim'ord c) ++ "': " ++ msg

instance Exception UnicodeException

hex :: Int -> String
hex n
  | n < 16 = [digit n]
  | otherwise = hex (n `quot` 16) ++ [digit (n `rem` 16)]
  where
    digit d = if d < 10 then prim'chr (48 + d) else prim'chr (87 + d)

strictDecode :: OnDecodeError
strictDecode msg b = throw (DecodeError msg b)

lenientDecode :: OnDecodeError
lenientDecode _ _ = Just '\xfffd'

strictEncode :: OnEncodeError
strictEncode msg c = throw (EncodeError msg c)

ignore :: OnError a b
ignore _ _ = Nothing

replace :: b -> OnError a b
replace c _ _ = Just c
