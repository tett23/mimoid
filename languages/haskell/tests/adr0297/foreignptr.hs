module Main where

import Foreign.ForeignPtr
import Foreign.Ptr

main :: IO ()
main = do
  p <- newForeignPtr_ (intPtrToPtr 4096) :: IO (ForeignPtr Int)
  q <- newForeignPtr_ (intPtrToPtr 4096)
  n <- newForeignPtr_ nullPtr :: IO (ForeignPtr Char)
  putStrLn (unwords [show (p == q), show (compare p q), show (p /= q), show (p < plusForeignPtr p 4), show (plusForeignPtr p 4 == p)])
  print (p, Just n)
  print (castForeignPtr (castForeignPtr p :: ForeignPtr Char) == p, castForeignPtr n < p)
  a <- mallocForeignPtr :: IO (ForeignPtr Int)
  b <- mallocForeignPtr
  print (a == b, a == a, compare a b == compare (address a) (address b))
  touchForeignPtr a >> touchForeignPtr b
  where
    address = show
