-- Bit operations on Int (ADR 0049). The operations are builtins of the lowering.
module Data.Bits ((.&.), (.|.), xor, shiftL, shiftR) where

(.&.), (.|.), xor :: Int -> Int -> Int
shiftL, shiftR :: Int -> Int -> Int
