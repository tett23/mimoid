module Main where
import Control.Arrow
import qualified Control.Category as C

-- Functions with many results.
newtype F a b = F { runF :: a -> [b] }

instance C.Category F where
  id = F (\x -> [x])
  F g . F f = F (\x -> concatMap g (f x))

instance Arrow F where
  arr f = F (\x -> [f x])
  first (F f) = F (\(b, d) -> [(c, d) | c <- f b])

instance ArrowZero F where zeroArrow = F (const [])
instance ArrowPlus F where F f <+> F g = F (\x -> f x ++ g x)
instance ArrowChoice F where left (F f) = F (either (map Left . f) (\d -> [Right d]))
instance ArrowApply F where app = F (\(F f, x) -> f x)

-- The other choice of methods, and a loop.
newtype G a b = G { runG :: a -> b }

instance C.Category G where { id = G id; G g . G f = G (g . f) }
instance Arrow G where { arr = G; G f *** G g = G (\ ~(a, b) -> (f a, g b)) }
instance ArrowChoice G where G f +++ G g = G (either (Left . f) (Right . g))
instance ArrowLoop G where loop (G f) = G (\b -> let (c, d) = f (b, d) in c)

two :: F Int Int
two = F (\x -> [x, x * 10])

main :: IO ()
main = do
  print ((C.id C.. (+ 1)) (1 :: Int), ((+ 1) C.<<< (* 2)) (5 :: Int), ((+ 1) C.>>> (* 2)) (5 :: Int))
  print (((+ 1) >>> (* 2) >>> show) (3 :: Int), (show <<< (+ 1)) (3 :: Int))
  print (first (+ 1) (1 :: Int, 'a'), second (+ 1) ('a', 1 :: Int))
  print (((+ 1) *** (* 2)) (1 :: Int, 2 :: Int), ((+ 1) &&& (* 2) >>> uncurry (-)) (5 :: Int))
  print (fst (first (+ 1) (1 :: Int, undefined :: Int)), (const 'k' *** const 'l') undefined)
  print (returnA 'r', ((+ 1) ^>> show) (1 :: Int), (show >>^ length) (123 :: Int))
  print ((show <<^ (+ 1)) (1 :: Int), (length ^<< show) (123 :: Int))
  print (runF (two *** two) (1, 2), runF (two &&& returnA) 3, runF (second two) ('x', 4))
  print (runF (two <+> arr negate <+> zeroArrow) 5, runF (zeroArrow :: F Int Int) 5)
  print (runF (right two) (Left 'n' :: Either Char Int), runF (right two) (Right 1 :: Either Char Int))
  print (runF (two +++ arr length) (Left 6 :: Either Int String), runF (two +++ arr length) (Right "ab"))
  print (runF (two ||| arr length) (Left 6 :: Either Int String), runF (two ||| arr length) (Right "ab"))
  print (runF app (two, 7), runF (leftApp two) (Left 8 :: Either Int Char), runF (leftApp two) (Right 'z'))
  print (runG (left (G (+ 1))) (Left 1 :: Either Int Int), runG (right (G (+ 1))) (Left 1 :: Either Int Int))
  print (runG (G show ||| G id) (Left (1 :: Int)), runG (G (show :: Int -> String) ||| G id) (Right "s"))
  print (runG (first (G (+ 1)) >>> second (G not)) (1 :: Int, True))
  print (take 5 (runG (loop (G (\(n, xs) -> (xs, n : map (* 2) xs)))) (1 :: Int)))
  print (runKleisli (Kleisli (\x -> Just (x + 1))) (1 :: Int))
  print (case ArrowMonad (F (\() -> "am")) of ArrowMonad f -> runF f ())
