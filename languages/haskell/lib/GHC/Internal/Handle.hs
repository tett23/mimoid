-- The handles (ADR 0196). `System.IO` exports the type and the three standard handles.
module GHC.Internal.Handle (Handle (..), handleNumber, handleName, stdin, stdout, stderr) where

-- The number and the name of the file. The number is the file descriptor for the standard
-- handles. A value at the top of a module is built for every use, so the name of those is not
-- here but in `handleName`.
data Handle = Prim'Handle Int String

instance Eq Handle where
  a == b = handleNumber a == handleNumber b

instance Show Handle where
  show h = "{handle: " ++ handleName h ++ "}"

handleNumber :: Handle -> Int
handleNumber (Prim'Handle n _) = n

handleName :: Handle -> String
handleName (Prim'Handle n name) = case n of
  0 -> "<stdin>"
  1 -> "<stdout>"
  2 -> "<stderr>"
  _ -> name

stdin :: Handle
stdin = Prim'Handle 0 ""

stdout :: Handle
stdout = Prim'Handle 1 ""

stderr :: Handle
stderr = Prim'Handle 2 ""
