-- Data.Ord (ADR 0069).
module Data.Ord
  ( Ordering (..)
  , Ord (..)
  , comparing
  , Down (..)
  ) where

import Prelude

comparing :: Ord a => (b -> a) -> b -> b -> Ordering
comparing p x y = compare (p x) (p y)

newtype Down a = Down { getDown :: a }
  deriving Eq

-- As if the type had no field name, like GHC (since base 4.15).
instance Show a => Show (Down a) where
  showsPrec d (Down x) = showParen (d > 10) (showString "Down " . showsPrec 11 x)

instance Read a => Read (Down a) where
  readsPrec d s0 =
    [ (Down x, rest)
    | d <= 10
    , 'D' : 'o' : 'w' : 'n' : c : s1 <- [skipSpaces s0]
    , c `elem` " \t\n\r([\"'"
    , (x, rest) <- readsPrec 11 (skipSpaces (c : s1))
    ]
      ++ [ (x, rest)
         | '(' : s1 <- [skipSpaces s0]
         , (x, s2) <- readsPrec 0 s1
         , ')' : rest <- [skipSpaces s2]
         ]

skipSpaces :: String -> String
skipSpaces = dropWhile (`elem` " \t\n\r")

instance Ord a => Ord (Down a) where
  compare (Down x) (Down y) = compare y x
  Down x < Down y = y < x
  Down x <= Down y = y <= x
  Down x > Down y = y > x
  Down x >= Down y = y >= x
  min (Down x) (Down y) = Down (max y x)
  max (Down x) (Down y) = Down (min y x)

instance Foldable Down where
  foldMap f (Down x) = f x

instance Bounded a => Bounded (Down a) where
  minBound = Down maxBound
  maxBound = Down minBound
