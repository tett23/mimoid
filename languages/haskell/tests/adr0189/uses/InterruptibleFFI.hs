{-# LANGUAGE InterruptibleFFI #-}
foreign import ccall interruptible "math.h sin" csin :: Double -> IO Double
main = csin 0 >>= print
