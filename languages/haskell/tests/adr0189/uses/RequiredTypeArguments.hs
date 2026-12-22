{-# LANGUAGE RequiredTypeArguments #-}
f :: forall a -> a -> a
f t x = (x :: t)
main = print (f Int 1)
