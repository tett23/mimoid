-- The handles (ADR 0196). `System.IO` exports the type and the three standard handles.
module GHC.Internal.Handle (Handle, handleNumber, stdin, stdout, stderr) where

-- The number and the name of the file. The number is the file descriptor for the standard
-- handles.
data Handle = Prim'Handle Int String

instance Eq Handle where
  a == b = handleNumber a == handleNumber b

instance Show Handle where
  show (Prim'Handle _ name) = "{handle: " ++ name ++ "}"

handleNumber :: Handle -> Int
handleNumber (Prim'Handle n _) = n

stdin :: Handle
stdin = Prim'Handle 0 "<stdin>"

stdout :: Handle
stdout = Prim'Handle 1 "<stdout>"

stderr :: Handle
stderr = Prim'Handle 2 "<stderr>"
