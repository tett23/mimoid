-- Bit operations on Int (ADR 0049).
module Data.Bits ((.&.), (.|.), xor, shiftL, shiftR) where

prim'andInt, prim'orInt, prim'xorInt, prim'shiftLInt, prim'shiftRInt :: Int -> Int -> Int

(.&.), (.|.), xor :: Int -> Int -> Int
(.&.) a b = prim'andInt a b
(.|.) a b = prim'orInt a b
xor a b = prim'xorInt a b

shiftL, shiftR :: Int -> Int -> Int
shiftL a n = prim'shiftLInt a n
shiftR a n = prim'shiftRInt a n
