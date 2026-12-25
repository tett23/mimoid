module Main where
import Control.Applicative (WrappedArrow (..), WrappedMonad (..))
import Data.Bool (bool, not, otherwise, (&&), (||))
import Data.Eq (Eq (..))
import qualified Data.List as L
import Text.Show (Show (..), ShowS, showChar, showListWith, showParen, showString, shows)

newtype P = P Int
instance Eq P where P a == P b = a `mod` 3 == b `mod` 3
instance Show P where showsPrec d (P n) = showParen (d > 10) (showString "P " . shows n)

angle :: Int -> ShowS
angle n = showChar '<' . shows n . showChar '>'

main :: IO ()
main = do
  print (bool 'f' 't' True, bool 'f' 't' False, bool 'f' undefined False)
  print (map (bool "no" "yes" . even) [1, 2 :: Int])
  print (not True || otherwise && False)
  print (P 1 == P 4, P 1 /= P 4, P 1 /= P 2)
  putStrLn (showListWith angle [1, 2, 3] "" ++ showListWith angle [] "!")
  print (Just (P 5))
  print (unzip3 [(1 :: Int, 'a', True), (2, 'b', False)], L.unzip3 [((), (), "x")])
  let (as, _, _) = unzip3 [(n, (), ()) | n <- [1 :: Int ..]]
  print (take 3 as)
  print (unwrapMonad (WrapMonad (Just 'm')), unwrapArrow (WrapArrow (+ 1)) (1 :: Int))
