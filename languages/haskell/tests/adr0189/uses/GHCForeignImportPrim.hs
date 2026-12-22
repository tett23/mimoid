{-# LANGUAGE GHCForeignImportPrim, MagicHash, UnliftedFFITypes #-}
import GHC.Exts
foreign import prim "stg_decodeDoublezu2Intzh" f# :: Double# -> Int#
main = print 1
