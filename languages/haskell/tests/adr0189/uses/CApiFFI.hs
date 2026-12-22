{-# LANGUAGE CApiFFI #-}
foreign import capi "math.h sin" csin :: Double -> Double
main = print (csin 0)
