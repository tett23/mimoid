-- The error of decoding UTF-8 (ADR 0049).
module Data.Text.Encoding.Error (UnicodeException (..)) where

import Data.Word (Word8)

data UnicodeException = DecodeError String (Maybe Word8)

instance Eq UnicodeException where
  DecodeError a x == DecodeError b y = a == b && x == y

instance Show UnicodeException where
  show (DecodeError msg Nothing) = "Cannot decode input: " ++ msg
  show (DecodeError msg (Just b)) = "Cannot decode byte '\\x" ++ hex2 b ++ "': " ++ msg

hex2 :: Word8 -> String
hex2 b = [digit (n `quot` 16), digit (n `rem` 16)]
  where
    n = fromIntegral b :: Int
    digit d = if d < 10 then prim'chr (48 + d) else prim'chr (87 + d)
