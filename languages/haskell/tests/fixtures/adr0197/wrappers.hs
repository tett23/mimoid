module Main where
import Control.Applicative (ZipList (..), liftA2)
import Data.Bits
import Data.Functor (unzip)
import Data.Functor.Const (Const (..))
import Data.Functor.Identity (Identity (..))
import Data.Ix
import Data.Ord (Down (..), clamp, comparing)
import Data.Semigroup (Semigroup (..))
import Data.String (IsString (..))
import Data.Tuple (Solo (..), getSolo, swap)
import Prelude hiding (unzip)

nan :: Double
nan = 0 / 0

main :: IO ()
main = do
  -- Functions.
  print (fmap (+ 1) (* 2) 5, ((+) <$> (* 2) <*> (+ 10)) 3, liftA2 (,) negate show 4, (pure 'x' :: Int -> Char) 1)
  print ((do { a <- (+ 1); b <- (* 2); return (a, b) }) 10)
  print ((show <> const "-" <> show) 3, mconcat [show, const "|", reverse . show] 12, (mempty :: Int -> String) 1)
  print (stimes 3 show 7, sequence [(+ 1), (* 2), subtract 3] 10, traverse (,) [1, 2] 'c')
  print ((comparing snd <> comparing fst) (1, 'b') (2, 'b'))
  -- Tuples.
  print (fmap negate ('a', 'b', 3), fmap negate (1, 2, 3, 4), fmap negate (1, 2, 3, 4, 5))
  print (fmap negate (1, 2, 3, 4, 5, 6), fmap negate (1, 2, 3, 4, 5, 6, 7), 0 <$ ('a', 'b'))
  print (("a", (+ 1)) <*> ("b", 2), ("a", [1], (+ 1)) <*> ("b", [2], 2), ("a", "b", "c", (+ 1)) <*> ("d", "e", "f", 2))
  print (("a", 1) >>= \x -> ("b", x + 1), ("a", "b", 1) >>= \x -> ("c", "d", x + 1), (pure 1 :: (String, Int)))
  print (liftA2 (+) ("a", 1) ("b", 2), ("a", 1) *> ("b", 2), ("a", 1) <* ("b", 2), sequenceA [("a", 1), ("b", 2)])
  print (unzip (Just (1, 'a')), unzip [(1, 'a'), (2, 'b')], clamp (0, 10) 11, clamp (0, 10) (-1), clamp (0, 10) 5)
  -- Solo.
  print (MkSolo 1, Just (MkSolo 'a'), getSolo (Solo 2), swap (1, 'a'), MkSolo 1 < MkSolo 2, MkSolo "a" <> MkSolo "b")
  print (fmap (+ 1) (MkSolo 1), MkSolo (+ 1) <*> MkSolo 2, MkSolo 1 >>= MkSolo . show, sum (MkSolo 3), traverse Just (MkSolo 1))
  print (case MkSolo 'q' of { Solo c -> c }, [MkSolo 1 .. MkSolo 3], range (MkSolo 1, MkSolo 3), (minBound :: Solo Bool), (mempty :: Solo String))
  -- Identity.
  print (Identity 1, Just (Identity (-1)), Identity 1 + 2 * 3, Identity 7 `div` 2, quotRem (Identity (-7)) 2, Identity 1.5 / 2)
  print (Identity "a" <> Identity "b", [Identity 1 .. Identity 3], (minBound :: Identity Bool), toRational (Identity 0.5), truncate (Identity 2.5) + 0)
  print (sqrt (Identity 4), Identity 2 ** 3, isNaN (Identity nan), Identity nan == Identity nan, Identity nan < 1, traverse Just (Identity 1))
  print (Identity 6 .&. (3 :: Identity Int), popCount (Identity (7 :: Int)), shiftL (Identity (1 :: Int)) 4, finiteBitSize (Identity 'a' `seq` Identity (0 :: Int)), testBit (Identity (5 :: Int)) 2)
  print (range (Identity 1, Identity 3), index (Identity 1, Identity 3) (Identity 2), (fromString "s" :: Identity String))
  -- Const.
  print (Const 1 :: Const Int (), Just (Const "a" :: Const String Int), (Const 1 :: Const Int ()) + 2, fmap not (Const 'c'))
  print (Const "a" <*> Const "b" :: Const String Int, traverse (\x -> Const [x]) [1, 2, 3], length (Const 'a'), traverse Just (Const 1 :: Const Int Int))
  print ([Const 1 .. Const 3 :: Const Int ()], (Const 3 :: Const Int ()) .|. 4, range (Const 1, Const 2 :: Const Int ()))
  -- Down.
  print (Down 1, Just (Down (-1)), Down 1 + 2, compare (Down 1) (Down 2), max (Down 1) (Down 2), Down "a" <> Down "b")
  print ([Down 'c' ..] !! 1, take 3 [Down (3 :: Int) ..], [Down 5, Down 3 .. Down (0 :: Int)], [Down 3 .. Down (1 :: Int)], succ (Down 'b'), pred (Down 'b'))
  print (fromEnum (Down 'a'), (toEnum (-98) :: Down Char), [Down False ..], (minBound :: Down Bool))
  print (fmap (+ 1) (Down 1), Down (+ 1) <*> Down 2, Down 1 >>= Down . show, sum (Down 3), traverse Just (Down 1))
  print (Down 1.5 / 2, properFraction (Down 1.5) :: (Int, Down Double), Down 6 .&. (3 :: Down Int), range (Down 3, Down 1), range (Down 1, Down 3))
