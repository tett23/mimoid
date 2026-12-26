{-# LANGUAGE CApiFFI #-}
-- The foreign declarations of Golem.Emet.Embed (ADR 0184 A3), copied from
-- golem 22a95e26a, with the types that they name.
module Embed where

import Foreign
import Foreign.C.ConstPtr
import Foreign.C.String
import Foreign.C.Types hiding (CChar)

data EmetEngine

data EmetProgram

type HostEffectCallback =
  CUIntPtr ->
  Ptr CChar ->
  CSize ->
  Ptr CChar ->
  CSize ->
  Ptr CChar ->
  CSize ->
  Ptr (Ptr CChar) ->
  Ptr CSize ->
  IO CInt

type HostModuleCallback =
  CUIntPtr ->
  Ptr CChar ->
  CSize ->
  Ptr CChar ->
  CSize ->
  Ptr CChar ->
  CSize ->
  Ptr (Ptr CChar) ->
  Ptr CSize ->
  IO CInt

type ParserCallback =
  Ptr Word8_ ->
  CSize ->
  Ptr (Ptr Word8_) ->
  Ptr CSize ->
  IO CInt

type CChar = Word8_

type Word8_ = CUChar

foreign import ccall safe "golem_emet_engine_new"
  c_engineNew :: IO (Ptr EmetEngine)
foreign import ccall safe "golem_emet_engine_free"
  c_engineFree :: Ptr EmetEngine -> IO ()
foreign import ccall safe "golem_emet_set_host_callback"
  c_setHostCallback :: Ptr EmetEngine -> FunPtr HostEffectCallback -> CUIntPtr -> IO CInt
foreign import ccall safe "golem_emet_register_host_module"
  c_registerHostModule ::
    Ptr EmetEngine ->
    Ptr Word8_ ->
    CSize ->
    FunPtr HostModuleCallback ->
    CUIntPtr ->
    Ptr (Ptr Word8_) ->
    Ptr CSize ->
    Ptr CSize ->
    IO CInt
foreign import ccall safe "golem_emet_load_memory_project"
  c_loadMemoryProject ::
    Ptr EmetEngine ->
    Ptr Word8_ ->
    CSize ->
    Ptr (Ptr EmetProgram) ->
    Ptr (Ptr Word8_) ->
    Ptr CSize ->
    Ptr CSize ->
    IO CInt
foreign import ccall safe "golem_emet_program_free"
  c_programFree :: Ptr EmetProgram -> IO ()
foreign import ccall safe "golem_emet_call_cbor"
  c_callCbor ::
    Ptr EmetProgram ->
    Ptr Word8_ ->
    CSize ->
    Ptr (Ptr Word8_) ->
    Ptr CSize ->
    Ptr CSize ->
    IO CInt
foreign import ccall safe "golem_emet_compile_cbor"
  c_compileCbor ::
    Ptr EmetProgram ->
    Ptr Word8_ ->
    CSize ->
    Ptr (Ptr Word8_) ->
    Ptr CSize ->
    Ptr CSize ->
    Ptr (Ptr Word8_) ->
    Ptr CSize ->
    Ptr CSize ->
    IO CInt
foreign import ccall safe "golem_emet_ide_query_cbor"
  c_ideQueryCbor ::
    Ptr EmetEngine ->
    Ptr Word8_ ->
    CSize ->
    Ptr (Ptr Word8_) ->
    Ptr CSize ->
    Ptr CSize ->
    IO CInt
foreign import ccall safe "golem_emet_explain_cbor"
  c_explainCbor ::
    Ptr Word8_ ->
    CSize ->
    Ptr (Ptr Word8_) ->
    Ptr CSize ->
    Ptr CSize ->
    IO CInt
foreign import ccall safe "golem_emet_bytes_free"
  c_bytesFree :: Ptr Word8_ -> CSize -> CSize -> IO ()
foreign import ccall safe "golem_emet_set_parser_callback"
  c_setParserCallback :: FunPtr ParserCallback -> IO CInt
foreign import ccall safe "golem_emet_grammar_source"
  c_grammarSource :: Ptr (Ptr Word8_) -> Ptr CSize -> Ptr CSize -> IO ()
foreign export ccall "golem_emet_hs_parse"
  hsParseCallback :: ParserCallback
foreign export ccall "golem_emet_hs_host_effect"
  hsHostEffectCallback :: HostEffectCallback
foreign export ccall "golem_emet_hs_host_module"
  hsHostModuleCallback :: HostModuleCallback
foreign import ccall safe "&golem_emet_hs_parse"
  c_hsParseCallback :: FunPtr ParserCallback
foreign import ccall safe "&golem_emet_hs_host_effect"
  c_hsHostEffectCallback :: FunPtr HostEffectCallback
foreign import ccall safe "&golem_emet_hs_host_module"
  c_hsHostModuleCallback :: FunPtr HostModuleCallback

hsParseCallback :: ParserCallback
hsParseCallback _ _ _ _ = pure 0

hsHostEffectCallback :: HostEffectCallback
hsHostEffectCallback = hsHostEffectCallback

hsHostModuleCallback :: HostModuleCallback
hsHostModuleCallback = hsHostModuleCallback
