{-# LANGUAGE CApiFFI #-}
-- The foreign declarations of Peg.CLib (ADR 0184 A3), copied from
-- peg-hs 3d6b7f2, with the types that they name.
module CLib where

import Foreign
import Foreign.C.ConstPtr
import Foreign.C.String
import Foreign.C.Types

data Loaded

foreign export ccall "peghs_hs_grammar_load" peghsLoad :: Ptr Word8 -> CSize -> Ptr (StablePtr Loaded) -> Ptr (Ptr Word8) -> Ptr CSize -> IO CInt
foreign export ccall "peghs_hs_grammar_free" peghsGrammarFree :: StablePtr Loaded -> IO ()
foreign export ccall "peghs_hs_parse" peghsParse :: StablePtr Loaded -> Ptr Word8 -> CSize -> CInt -> Ptr (Ptr Word8) -> Ptr CSize -> IO CInt
foreign export ccall "peghs_hs_free" peghsFree :: Ptr Word8 -> IO ()
foreign export ccall "peghs_hs_version" peghsVersion :: IO CString

peghsLoad :: Ptr Word8 -> CSize -> Ptr (StablePtr Loaded) -> Ptr (Ptr Word8) -> Ptr CSize -> IO CInt
peghsLoad _ _ _ _ _ = pure 0

peghsGrammarFree :: StablePtr Loaded -> IO ()
peghsGrammarFree _ = pure ()

peghsParse :: StablePtr Loaded -> Ptr Word8 -> CSize -> CInt -> Ptr (Ptr Word8) -> Ptr CSize -> IO CInt
peghsParse _ _ _ _ _ _ = pure 0

peghsFree :: Ptr Word8 -> IO ()
peghsFree _ = pure ()

peghsVersion :: IO CString
peghsVersion = pure nullPtr
