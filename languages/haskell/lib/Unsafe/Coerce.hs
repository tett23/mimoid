-- Unsafe.Coerce (ADR 0049): `unsafeCoerce` is the identity on values.
module Unsafe.Coerce (unsafeCoerce) where

prim'unsafeCoerce :: a -> b

unsafeCoerce :: a -> b
unsafeCoerce x = prim'unsafeCoerce x
