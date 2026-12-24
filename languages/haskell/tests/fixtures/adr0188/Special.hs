module Main where
toF :: (Real a, Fractional b) => a -> b
toF x = realToFrac x
main :: IO ()
main = do
  print (map realToFrac [0 / 0, 1 / 0, -1 / 0, -0.0 :: Double] :: [Double])
  print (map realToFrac [0 / 0, 1 / 0, -1 / 0, -0.0 :: Float] :: [Double])
  print (map toF [0 / 0, 1 / 0, -1 / 0, -0.0 :: Double] :: [Float])
  print (realToFrac (-0.0 :: Double) :: Double, realToFrac (-0.0 :: Float) :: Float)
