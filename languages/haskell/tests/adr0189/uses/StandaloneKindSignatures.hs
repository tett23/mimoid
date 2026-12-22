{-# LANGUAGE StandaloneKindSignatures #-}
import Data.Kind
type T :: Type -> Type
data T a = T a
main = case T 1 of T n -> print n
