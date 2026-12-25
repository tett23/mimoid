module Main where
import Control.DeepSeq (rnf)
import Control.Exception
import Control.Monad.Fix (mfix)
import Control.Monad.Zip (munzip, mzip, mzipWith)
import Data.Complex
import qualified Data.Foldable1 as F1
import Data.Functor.Classes (liftEq, showsPrec1)
import Data.List.NonEmpty (NonEmpty (..))
import Foreign.Marshal.Alloc (alloca)
import Foreign.Storable

main :: IO ()
main = do
  print ((1 :+ 2) == (1 :+ 2 :: Complex Int), (1 :+ 2) /= (1 :+ 3 :: Complex Int))
  print (sum (1 :+ 2 :: Complex Int), foldr (:) [] ('a' :+ 'b'), length (1 :+ 2 :: Complex Int))
  print (fmap (+ 1) (1 :+ 2 :: Complex Int), (,) 'k' <$> (1 :+ 2 :: Complex Int))
  print (traverse (\x -> if x > 0 then Just (x * 2) else Nothing) (1 :+ 2 :: Complex Int))
  r <- traverse (\x -> print x >> return (x + 1)) (1 :+ 2 :: Complex Int)
  print r
  print (pure 'p' :: Complex Char, ((+ 1) :+ (* 2)) <*> (10 :+ 20) :: Complex Int)
  print ((1 :+ 2) >>= \x -> (x * 10) :+ (x * 100) :: Complex Int)
  print (mzip (1 :+ 2 :: Complex Int) ('a' :+ 'b'), mzipWith (+) (1 :+ 2) (3 :+ 4 :: Complex Int))
  print (munzip ((1 :: Int, 'a') :+ (2, 'b')))
  print (fmap (take 3) (mfix (\xs -> (1 : xs) :+ (2 : xs)) :: Complex [Int]))
  print (liftEq (\a b -> a == length b) (1 :+ 2) ("a" :+ "bc"))
  putStrLn (showsPrec1 7 (1 :+ (-2) :: Complex Int) "")
  print (F1.toNonEmpty (1 :+ 2 :: Complex Int), F1.foldMap1 (: []) ('a' :+ 'b'), F1.maximum (3 :+ 1 :: Complex Int))
  print (sizeOf (0 :: Complex Double), alignment (0 :: Complex Double), sizeOf (0 :: Complex Float))
  alloca $ \p -> do
    poke p (1.5 :+ (-2.5) :: Complex Double)
    z <- peek p
    x <- peekByteOff p 8 :: IO Double
    print (z, x)
  e <- try (evaluate (rnf ([1, 2] :+ [3, error "deep"] :: Complex [Int])))
  putStrLn (either (\(ErrorCall m) -> m) show e)
