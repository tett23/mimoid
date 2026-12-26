{-# LANGUAGE CApiFFI #-}
module Main where

import Data.ByteString (ByteString)
import Data.ByteString qualified as BS
import Data.ByteString.Unsafe qualified as BU
import Foreign
import Foreign.C.String (CString, peekCString)
import Foreign.C.Types
import System.Environment (getArgs)

-- ADR 0184 A4: a part of the declarations of Golem.Font, and the numbers that they read.
data CFont

foreign import capi safe "golem_font.h golem_font_open" c_open :: Ptr Word8 -> CSize -> Word16 -> IO (Ptr CFont)
foreign import capi unsafe "golem_font.h &golem_font_close" c_close :: FunPtr (Ptr CFont -> IO ())
foreign import capi unsafe "golem_font.h golem_font_upem" c_upem :: Ptr CFont -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_num_glyphs" c_numGlyphs :: Ptr CFont -> IO CInt
foreign import capi unsafe "golem_font.h golem_font_extents" c_extents :: Ptr CFont -> Ptr Int32 -> Ptr Int32 -> Ptr Int32 -> IO ()
foreign import capi unsafe "golem_font.h golem_font_postscript_name" c_psName :: Ptr CFont -> IO CString

openFont :: ByteString -> IO (Ptr CFont)
openFont bytes =
  BU.unsafeUseAsCStringLen bytes $ \(ptr, len) ->
    c_open (castPtr ptr) (fromIntegral len) 1000

main :: IO ()
main = getArgs >>= mapM_ (\path -> do
  bytes <- BS.readFile path
  p <- openFont bytes
  if p == nullPtr then putStrLn "unreadable" else do
    fp <- newForeignPtr c_close p
    withForeignPtr fp $ \q -> do
      n <- c_numGlyphs q
      u <- c_upem q
      ext <- allocaArray 3 $ \arr -> do
        c_extents q arr (arr `plusPtr` 4) (arr `plusPtr` 8)
        peekArray 3 arr
      name <- c_psName q >>= peekCString
      print (n, u, ext, name))
