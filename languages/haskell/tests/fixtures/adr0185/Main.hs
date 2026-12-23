module Main where
import Data.Bits
import GHC.Num.Integer (integerLog2)

-- The bound of golem's `intLimit`.
intLimit :: Integer
intLimit = 2 ^ (4096 :: Int) :: Integer

digitSum :: Integer -> Int
digitSum = sum . map (\c -> fromEnum c - 48) . show

divisions :: Integer -> Integer -> ((Integer, Integer), (Integer, Integer), Bool)
divisions a b =
  ( (quot a b `mod` 1000000007, rem a b `mod` 1000000007)
  , (div a b `mod` 1000000007, mod a b `mod` 1000000007)
  , quotRem a b == (quot a b, rem a b) && divMod a b == (div a b, mod a b)
      && quot a b * b + rem a b == a && div a b * b + mod a b == a )

main :: IO ()
main = do
  print intLimit
  print (negate intLimit)
  print (intLimit - 1 + 1 == intLimit, intLimit * intLimit == 2 ^ (8192 :: Int))
  let a = 3 ^ (20000 :: Int) :: Integer
      b = 7 ^ (3000 :: Int) :: Integer
  mapM_ print [divisions x y | x <- [a, negate a], y <- [b, negate b, 5, -5]]
  print (divisions 5 a, divisions (-5) a)
  print ((digitSum a, length (show a)), read (show b) == b, read (show (negate b)) == negate b)
  print (shiftR (2 ^ (5000 :: Int)) 4096 == (2 ^ (904 :: Int) :: Integer))
  print (shiftR (negate (2 ^ (5000 :: Int))) 4999 :: Integer, shiftR (negate a) 100000 :: Integer)
  print (shiftL 1 5000 == (2 ^ (5000 :: Int) :: Integer), shiftR a (2 ^ (40 :: Int)))
  print (testBit intLimit 4096, testBit intLimit 4095, popCount (intLimit - 1))
  print ((intLimit .|. 5) - intLimit, (a .&. negate a), xor a a)
  print (map integerLog2 [intLimit - 1, intLimit, a, 1, 0, 18446744073709551616])
  print (fromInteger intLimit :: Double, fromInteger (negate a) :: Double)
  print (fromInteger (quot a (3 ^ (19400 :: Int))) :: Double)
  print (fromInteger (a + 1) :: Int)
  print (gcd (a * b) (b * 21) == b * 3)
