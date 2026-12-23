{-# LANGUAGE CApiFFI #-}
-- I9, I10, I11: addresses of C and of Haskell arrays.
module Main where

import Control.Exception
import qualified Data.ByteString as BS
import qualified Data.ByteString.Unsafe as BU
import Data.Word (Word8)
import Foreign
import Foreign.C.ConstPtr
import Foreign.C.String
import Foreign.C.Types

foreign import capi "ffi.h offset" offset :: Ptr a -> CInt -> IO (Ptr a)
foreign import ccall "write_address" writeAddress :: Ptr CString -> IO CInt
foreign import ccall "follow" follow :: Ptr (Ptr CInt) -> IO CInt
foreign import ccall safe "sum_after_calls"
  sumAfterCalls :: Ptr CInt -> CInt -> FunPtr (CInt -> IO CInt) -> CInt -> IO CLong
foreign import ccall safe "free_from_callback"
  freeFromCallback :: FunPtr (CInt -> IO CString) -> CInt -> IO CInt
foreign import ccall "is_null" isNull :: Ptr a -> CSize -> IO CInt
foreign import capi "ffi.h c_malloc" cMalloc :: CSize -> IO (Ptr a)
foreign import ccall "put_int" putInt :: Ptr CInt -> CInt -> IO ()
foreign import capi "ffi.h get_int" getInt :: ConstPtr CInt -> IO CInt
foreign import ccall unsafe "string.h strlen" c_strlen :: CString -> IO CSize
foreign import ccall "&hs_churn" churnPtr :: FunPtr (CInt -> IO CInt)
foreign import ccall "&hs_make" makePtr :: FunPtr (CInt -> IO CString)

foreign export ccall "hs_churn" churn :: CInt -> IO CInt
foreign export ccall "hs_make" make :: CInt -> IO CString

-- Allocates and drops arrays of many sizes.
churn :: CInt -> IO CInt
churn n =
  allocaArray (fromIntegral n `mod` 50 + 1) $ \p -> do
    poke p n
    x <- peek p
    let b = BS.pack (replicate (fromIntegral n `mod` 30) 255)
    pure (x + fromIntegral (BS.length b))

make :: CInt -> IO CString
make n = do
  p <- mallocBytes 3
  pokeArray p [castCharToCChar (toEnum (97 + fromIntegral n)), 98, 0]
  pure p

main :: IO ()
main = do
  p <- cMalloc 64 :: IO (Ptr Word8)
  q <- offset (p `plusPtr` 3) 5
  print (q == p `plusPtr` 8, q `minusPtr` p)
  print (q > p, compare p p)
  free p
  z <- mallocBytes 0 :: IO (Ptr Word8)
  free z
  print =<< alloca (\x -> alloca (\y -> pure (x == (y :: Ptr CInt))))

  xs <- withArrayLen [1, 2, 3, 4] (\n a -> sumAfterCalls a (fromIntegral n) churnPtr 10000)
  print xs
  freeFromCallback makePtr 1000 >>= print

  r <- alloca $ \out -> do
    n <- writeAddress out
    s <- peek out
    t <- peekCString s
    free s
    pure (n, t)
  print r
  print =<< alloca (\cell -> with cell (\pp -> poke cell 77 >> follow pp))
  print =<< with 5 (\cell -> with cell (\pp -> peek pp >>= \c -> poke c (6 :: CInt) >> peek cell))
  print =<< alloca (\cell -> putInt cell 1 >> peek cell >>= \a -> putInt cell 2 >> peek cell >>= \b -> pure (a, b))
  print =<< with 9 (getInt . ConstPtr)

  -- GHC passes NULL here, and mimoid does not (ADR 0184).
  print =<< BU.unsafeUseAsCStringLen BS.empty (\(e, n) -> isNull e (fromIntegral n))
  fp <- mallocForeignPtrBytes 0 :: IO (ForeignPtr Word8)
  print =<< withForeignPtr fp (\e -> isNull e 3)
  print =<< BS.useAsCString (BS.pack [104, 105]) c_strlen
  t <- try (BU.unsafeUseAsCStringLen (BS.pack [1, 2]) (\_ -> throwIO (ErrorCall "inside"))) :: IO (Either ErrorCall ())
  putStrLn (either (const "caught") (const "no exception") t)

  m <- cMalloc 4 :: IO (Ptr Word8)
  pokeArray m [9, 8, 7, 6]
  b <- BU.unsafePackMallocCStringLen (castPtr m, 4)
  print (BS.unpack b)
  c <- withCStringLen "\955x" BS.packCStringLen
  print (BS.unpack c)
  withCString "h\233llo \128512" (\s -> (,) <$> c_strlen s <*> peekCString s) >>= print
  withCWString "w\955" peekCWString >>= print
  doubles <- withArray [1.5, -0.25 :: CDouble] (peekArray 2)
  floats <- withArray [0.1, 2 :: CFloat] (peekArray 2)
  words16 <- withArray [65535, 1 :: Word16] (peekArray 2)
  ints8 <- withArray [-1, 127 :: Int8] (peekArray 2)
  print (doubles, floats)
  print (words16, ints8)
