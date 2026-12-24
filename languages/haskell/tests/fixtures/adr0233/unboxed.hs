{-# LANGUAGE MagicHash #-}
module Main where
import GHC.Exts
import Prelude hiding ((-))
infixl 6 -
(-) :: Int# -> Int# -> Int
a - b = I# (a *# 100# +# b)
h :: Int# -> Int
h -3# = 1
h v = I# (v +# 1#)
k :: Int# -> Int# -> Int
k -1# -2# = 9
k a b = I# (a +# b)
f :: Int -> Int# -> Int
f (I# a) b = I# (a +# b)
main :: IO ()
main = do
  print (let n = 5# in n-1#)
  print (let n = 5# in n - 1#)
  print (let n = 5# in (n)-1#)
  print (let n' = 5# in n'-1#)
  print (h -3#)
  print (h -4#)
  print (k -1# -2#)
  print (k 1# -2#)
  print (f (I# 3#) -1# + 2)
  print [h -3#, I# -1#]
  print (case -1# of { -1# -> 1 :: Int; _ -> 0 })
