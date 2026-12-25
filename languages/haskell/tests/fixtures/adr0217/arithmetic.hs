module Main where
import Data.Complex

type C = Complex Double

main :: IO ()
main = do
  print ((3 :+ 4) * (3 :+ 4) :: C)
  print ((3 :+ 4) / (1 :+ 1) :: C)
  print ((3 :+ 4) + (0.5 :+ (-1)) :: C, (3 :+ 4) - (0.5 :+ (-1)) :: C)
  print (magnitude (3e200 :+ 4e200 :: C), magnitude (3e-200 :+ 4e-200 :: C))
  print (phase ((-1) :+ 0 :: C), phase ((-1) :+ (-0.0) :: C))
  print (phase (0 :+ (-0.0) :: C))
  print (sqrt ((-4) :+ 0) :: C, sqrt ((-4) :+ (-0.0)) :: C)
  print (sqrt (3 :+ 4) :: C, sqrt (3 :+ (-4)) :: C, sqrt 0 :: C)
  print (0 ** 0 :: C, 0 ** 2 :: C, 0 ** (-1) :: C)
  print (0 ** (0 :+ 1) :: C, ((1 / 0) :+ 0) ** 2 :: C, ((1 / 0) :+ 0) ** (-2) :: C)
  print (negate (1 :+ (-2)) :: C, abs (3 :+ (-4)) :: C, signum (3 :+ (-4)) :: C, signum 0 :: C)
  print (7 :: C, 0.75 :: C, pi :: C)
  print (conjugate (1 :+ 2) :: C, realPart (1 :+ 2 :: C), imagPart (1 :+ 2 :: C))
  print ((1.5 :+ 2) * (0.5 :+ (-1)) :: Complex Float, magnitude (3 :+ 4 :: Complex Float))
