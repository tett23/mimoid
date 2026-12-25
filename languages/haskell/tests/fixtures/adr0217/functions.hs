module Main where
import Data.Complex
import Numeric (Floating (..))

type C = Complex Double

line :: String -> C -> IO ()
line name (a :+ b) = putStrLn (name ++ " " ++ show a ++ " " ++ show b)

main :: IO ()
main = do
  line "polar" (uncurry (:+) (polar (3 :+ 4)))
  line "phase" (phase (3 :+ 4 :: C) :+ phase ((-3) :+ (-4) :: C))
  line "mkPolar" (mkPolar 2 (pi / 2))
  line "cis" (cis pi)
  line "log1p" (log1p ((-0.1) :+ 0.2))
  line "log1p-far" (log1p (2 :+ 1))
  line "log" (log (1 + ((-0.1) :+ 0.2)))
  line "log-i" (log (0 :+ 1))
  line "exp" (exp (0 :+ pi))
  line "expm1" (expm1 (0.1 :+ 0.2))
  line "expm1-far" (expm1 (1 :+ 2))
  line "power" (2 ** (0.5 :+ 0))
  line "logBase" (logBase 2 (3 :+ 4))
  mapM_ (\(name, f) -> line name (f (1 :+ 1)) >> line name (f (0.25 :+ (-0.5))))
    [ ("sin", sin), ("cos", cos), ("tan", tan)
    , ("sinh", sinh), ("cosh", cosh), ("tanh", tanh)
    , ("asin", asin), ("acos", acos), ("atan", atan)
    , ("asinh", asinh), ("acosh", acosh), ("atanh", atanh)
    ]
