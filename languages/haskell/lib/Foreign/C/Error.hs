{-# LANGUAGE CApiFFI #-}
-- Foreign.C.Error (ADR 0184). `getErrno` is the `errno` that the last C function left.
module Foreign.C.Error
  ( Errno (..)
  , eOK
  , eNOENT
  , eINTR
  , eACCES
  , eEXIST
  , eINVAL
  , eAGAIN
  , eWOULDBLOCK
  , ePIPE
  , getErrno
  , resetErrno
  , errnoToIOError
  , throwErrno
  , throwErrnoIf
  , throwErrnoIf_
  , throwErrnoIfRetry
  , throwErrnoIfRetry_
  , throwErrnoIfMinus1
  , throwErrnoIfMinus1_
  , throwErrnoIfMinus1Retry
  , throwErrnoIfMinus1Retry_
  , throwErrnoIfNull
  ) where

import Control.Exception (IOErrorType (..), IOException (..), throwIO)
import Foreign.C.Types (CInt (..))
import Foreign.Ptr (Ptr, nullPtr)
import Foreign.C.String (CString, peekCString)

newtype Errno = Errno CInt

instance Eq Errno where
  Errno a == Errno b = a == b

eOK, eNOENT, eINTR, eACCES, eEXIST, eINVAL, eAGAIN, eWOULDBLOCK, ePIPE :: Errno
eOK = Errno 0

getErrno :: IO Errno
resetErrno :: IO ()
errorText :: CInt -> IO String

foreign import capi "errno.h value ENOENT" c_ENOENT :: CInt
foreign import capi "errno.h value EINTR" c_EINTR :: CInt
foreign import capi "errno.h value EACCES" c_EACCES :: CInt
foreign import capi "errno.h value EEXIST" c_EEXIST :: CInt
foreign import capi "errno.h value EINVAL" c_EINVAL :: CInt
foreign import capi "errno.h value EAGAIN" c_EAGAIN :: CInt
foreign import capi "errno.h value EWOULDBLOCK" c_EWOULDBLOCK :: CInt
foreign import capi "errno.h value EPIPE" c_EPIPE :: CInt
foreign import ccall unsafe "mimoid_ffi_get_errno" c_getErrno :: IO CInt
foreign import ccall unsafe "mimoid_ffi_set_errno" c_setErrno :: CInt -> IO ()
foreign import capi "string.h strerror" c_strerror :: CInt -> IO CString

eNOENT = Errno c_ENOENT
eINTR = Errno c_EINTR
eACCES = Errno c_EACCES
eEXIST = Errno c_EEXIST
eINVAL = Errno c_EINVAL
eAGAIN = Errno c_EAGAIN
eWOULDBLOCK = Errno c_EWOULDBLOCK
ePIPE = Errno c_EPIPE

getErrno = fmap Errno c_getErrno
resetErrno = c_setErrno 0
errorText n = c_strerror n >>= peekCString

errnoToIOError :: String -> Errno -> String -> Maybe String -> IOException
errnoToIOError loc errno@(Errno n) text path = IOError Nothing kind loc text (Just n) path
  where
    kind
      | errno == eNOENT = DoesNotExistError
      | errno == eACCES = PermissionError
      | otherwise = UnsupportedOperation

throwErrno :: String -> IO a
throwErrno loc = do
  Errno n <- getErrno
  text <- errorText n
  throwIO (errnoToIOError loc (Errno n) text Nothing)

throwErrnoIf :: (a -> Bool) -> String -> IO a -> IO a
throwErrnoIf bad loc act = act >>= \r -> if bad r then throwErrno loc else pure r

throwErrnoIf_ :: (a -> Bool) -> String -> IO a -> IO ()
throwErrnoIf_ bad loc act = throwErrnoIf bad loc act >> pure ()

throwErrnoIfRetry :: (a -> Bool) -> String -> IO a -> IO a
throwErrnoIfRetry bad loc act = do
  r <- act
  if bad r
    then do
      e <- getErrno
      if e == eINTR then throwErrnoIfRetry bad loc act else throwErrno loc
    else pure r

throwErrnoIfRetry_ :: (a -> Bool) -> String -> IO a -> IO ()
throwErrnoIfRetry_ bad loc act = throwErrnoIfRetry bad loc act >> pure ()

throwErrnoIfMinus1 :: (Eq a, Num a) => String -> IO a -> IO a
throwErrnoIfMinus1 = throwErrnoIf (\r -> r == -1)

throwErrnoIfMinus1_ :: (Eq a, Num a) => String -> IO a -> IO ()
throwErrnoIfMinus1_ = throwErrnoIf_ (\r -> r == -1)

throwErrnoIfMinus1Retry :: (Eq a, Num a) => String -> IO a -> IO a
throwErrnoIfMinus1Retry = throwErrnoIfRetry (\r -> r == -1)

throwErrnoIfMinus1Retry_ :: (Eq a, Num a) => String -> IO a -> IO ()
throwErrnoIfMinus1Retry_ = throwErrnoIfRetry_ (\r -> r == -1)

throwErrnoIfNull :: String -> IO (Ptr a) -> IO (Ptr a)
throwErrnoIfNull = throwErrnoIf (\p -> p == nullPtr)
