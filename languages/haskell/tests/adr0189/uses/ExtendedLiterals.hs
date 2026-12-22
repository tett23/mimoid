{-# LANGUAGE ExtendedLiterals, MagicHash #-}
import GHC.Exts
main = print (W# (word8ToWord# 1#Word8))
