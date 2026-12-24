module Main where
import Data.Bits
import Data.Word
import GHC.Float

-- xorshift64 from a fixed seed.
next :: Word64 -> Word64
next a = let b = a `xor` shiftL a 13; c = b `xor` shiftR b 7 in c `xor` shiftL c 17

finite :: RealFloat a => a -> Bool
finite x = not (isNaN x || isInfinite x)

main :: IO ()
main = do
  let bits = iterate next 88172645463325252
      doubles = take 1000 (filter finite (map castWord64ToDouble bits))
      floats = take 1000 (filter finite (map (castWord32ToFloat . fromIntegral . (`shiftR` 32)) bits))
  print (length [x | x <- doubles, fromRational (toRational x) /= x])
  print (length [x | x <- floats, fromRational (toRational x) /= x])
  print (sum (map (fromIntegral . castDoubleToWord64 . fromRational . (/ 3) . toRational) doubles) :: Word64)
  print (sum (map (fromIntegral . castFloatToWord32 . fromRational . (/ 3) . toRational) floats) :: Word64)
  print (sum (map (fromIntegral . castFloatToWord32 . fromRational . toRational) doubles) :: Word64)
