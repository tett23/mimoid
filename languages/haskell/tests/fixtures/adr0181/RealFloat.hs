module Main where

nan, inf :: Double
nan = 0 / 0
inf = 1 / 0

ds :: [Double]
ds = [0, -0.0, 1, -1.5, 1.5, 2.7, -2.7, 2.5, 5.0e-324, -2.2250738585072014e-308, 1.7976931348623157e308, inf, -inf, nan, 9.223372036854775808e18, 1.0e19, -1.0e19, 9007199254740993, 0.1, 123.456, 1.0e7, 9999999, 0.05]

fs :: [Float]
fs = [0, -0.0, 1, -1.5, 2.5, 1.0e-45, -1.1754944e-38, 3.4028235e38, inf', -inf', nan', 1.0e19, 16777217, 0.1, 123.456, 1.0e-40]
  where inf' = 1 / 0
        nan' = 0 / 0

rf :: RealFloat a => (a -> String) -> a -> String
rf sh x = unwords
  [ show (fixNan (decodeFloat x)), show (exponent x), sh (significand x), show (isNaN x), show (isInfinite x)
  , show (isDenormalized x), show (isNegativeZero x), show (isIEEE x), show (floatDigits x), show (floatRadix x), show (floatRange x)
  , sh (scaleFloat (-1074) x), sh (scaleFloat 1 x), sh (scaleFloat 5000 x), sh (scaleFloat (-60) x), sh (signum x), sh (recip x), sh (x ^^ (-3 :: Int)), sh (x ^^ (3 :: Int)) ]
  where fixNan (m, e) = (if isNaN x then abs m else m, e)

main :: IO ()
main = do
  mapM_ (putStrLn . rf show) ds
  mapM_ (putStrLn . rf show) fs
  putStrLn (unwords [show (atan2 y x) | y <- [0, -0.0, 1, -1, inf, -inf, nan], x <- [0, -0.0, 1, -1, inf, -inf, nan :: Double]])
  putStrLn (unwords [show (atan2 y x) | y <- [0, -0.0, 1, -1], x <- [0, -0.0, 1, -1 :: Float]])
  print [encodeFloat m e :: Double | m <- [9007199254740995, 2 ^ (64 :: Int) + 6144, 3, -3, 0, 2 ^ (63 :: Int), 2 ^ (200 :: Int) - 1, -(2 ^ (200 :: Int)) + 1, 1], e <- [0, -1075, -1074, -1140, 900, 1023, 1024, 100000, -100000]]
  print [encodeFloat m e :: Float | m <- [9007199254740995, 16777217, 16777219, 2 ^ (64 :: Int) + 6144, 3, -3, 0, 2 ^ (200 :: Int) - 1, 1, 2^(54::Int)+2^(29::Int)+1], e <- [0, -150, -149, -151, -75, 50, 127, 128, 100000]]
  print (map fromEnum ds, map fromEnum fs)
  print (map succ ds)
  print (map pred ds)
  print (toEnum 3 :: Double)
  print (toEnum (2^(62::Int)+1) :: Float)
  print (([0.1 .. 1.0] :: [Double]))
  print (([3, 2.5 .. 1] :: [Double]))
  print (([3 .. 1] :: [Double]))
  print (([0.1, 0.2 .. 1.0] :: [Double]))
  print (([1.0 .. 3.5] :: [Double]))
  print ((take 3 [1.5 ..] :: [Double]))
  print ((take 3 [1.5, 1.7 ..] :: [Double]))
  print ([1, 1 .. 0 :: Double])
  print (([0.1 .. 1.0] :: [Double]))
  print ([0.1, 0.2 .. 1.0 :: Float])
