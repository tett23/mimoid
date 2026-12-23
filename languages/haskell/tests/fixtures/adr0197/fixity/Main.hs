module Main where

import qualified A
import qualified B
import C
import Data.Function ((&))
import Prelude hiding ((<>))

-- The top level and the locals below give the same operator different fixities.
infixl 6 +++
(+++) :: Int -> Int -> Int
(+++) = (-)

-- No declaration: infixl 9.
(<>) :: Int -> Int -> Int
a <> b = a - b

inLet :: Int
inLet = let infixr 5 +++; (+++) = (-) in 10 +++ 3 +++ 1

onlyLet :: Int
onlyLet = let { infixr 0 ***; (***) :: Int -> Int -> Int; a *** b = a - b } in 5 *** 3 *** 1

inWhere :: Int
inWhere = 10 +++ 3 +++ 1 + minus 10 3 1
  where
    infixr 5 +++
    a +++ b = a - b
    infixl 3 `less`
    less :: Int -> Int -> Int
    less a b = a - b
    minus a b c = a `less` b + c

-- An operator without a declaration of its own does not take the one of the name it hides.
argument :: (Int -> Int -> Int) -> Int
argument (+++) = 10 +++ 3 * 2

lambda :: Int
lambda = (\(+) -> 2 * 3 + 4) (-)

casePattern :: Int
casePattern = case (div, mod) of
  (div, (*)) -> 1 + 20 `div` 3 * 4

nested :: [Int]
nested =
  let infixr 5 +++
      (+++) = (-)
      outer = 10 +++ 3 +++ 1
      inner = let (+++) = subtract in 10 +++ 3 +++ 1
      hidden (+++) = 10 +++ 3 +++ 1
   in [outer, inner, hidden (-), 10 +++ 3 +++ 1]

binding :: Int
binding = 10 .- 3 .- 1
  where
    infixr 4 .-
    ((.-), _) = ((-), ())

inDo :: [Int]
inDo = do
  let infixr 5 |-|
      (|-|) = (-)
  x <- [10, 20]
  let y = x |-| 3 |-| 1
  (|-|) <- [(-)]
  [y, x |-| 3 |-| 1]

main :: IO ()
main = do
  print (10 A.<+> 3 A.<+> 2, 10 B.<+> 3 B.<+> 2)
  print [10 +++ 3 +++ 1, inLet, onlyLet, inWhere]
  print [10 - 4 <> 3, argument (-), lambda, casePattern]
  print (nested, binding, inDo)
  print (20 .+ 5 .+ (1 :: Int), (20 :: Int) `outside` 5 `outside` 1, 20 .* 5 .* 1)
  print (1 + 2 & (* 2))
