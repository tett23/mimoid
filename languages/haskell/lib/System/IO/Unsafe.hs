-- System.IO.Unsafe (ADR 0069).
module System.IO.Unsafe
  ( unsafePerformIO
  , unsafeDupablePerformIO
  ) where

prim'runIO :: IO a -> a

unsafePerformIO :: IO a -> a
unsafePerformIO m = prim'runIO m

unsafeDupablePerformIO :: IO a -> a
unsafeDupablePerformIO m = prim'runIO m
