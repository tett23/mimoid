-- GHC.IO.Encoding (ADR 0184). Every encoding here is UTF-8.
module GHC.IO.Encoding
  ( TextEncoding
  , utf8
  , getFileSystemEncoding
  , getForeignEncoding
  , getLocaleEncoding
  ) where

newtype TextEncoding = TextEncoding String

instance Show TextEncoding where
  show (TextEncoding name) = name

utf8 :: TextEncoding
utf8 = TextEncoding "UTF-8"

getFileSystemEncoding, getForeignEncoding, getLocaleEncoding :: IO TextEncoding
getFileSystemEncoding = pure utf8
getForeignEncoding = pure utf8
getLocaleEncoding = pure utf8
