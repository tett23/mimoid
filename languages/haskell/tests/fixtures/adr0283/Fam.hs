{-# LANGUAGE AllowAmbiguousTypes, DataKinds, FlexibleContexts, InstanceSigs #-}
{-# LANGUAGE RankNTypes, ScopedTypeVariables, TypeApplications, TypeFamilies, UndecidableInstances #-}
module Fam where

import GHC.TypeLits (KnownSymbol, symbolVal)

data Proxy s = Proxy

type family Elem c

type instance Elem [a] = a
type instance Elem (Maybe a) = a

class Container f where
  type Key f
  empty :: f
  insert :: Key f -> f -> f
  toKeys :: f -> [Key f]
  insertAll :: [Key f] -> f -> f
  insertAll ks c = go ks
    where
      go :: [Key f] -> f
      go = foldr insert c

instance Container [a] where
  type Key [a] = a
  empty = []
  insert = (:)
  toKeys = id

newtype Bag = Bag [Int]

instance Container Bag where
  type Key Bag = Int
  empty = Bag []
  insert k (Bag ks) = Bag (k + 1 : ks)
  toKeys (Bag ks) = ks

firstKey :: (Container f, Key f ~ Int) => f -> Int
firstKey c = sum (take 1 (toKeys c)) + 1

headOr :: (c ~ [a], Elem c ~ a) => Elem c -> c -> a
headOr d [] = d
headOr _ (x : _) = x

class (Elem c ~ Char) => Text c where
  render :: c -> [Elem c]
  render _ = "none"
  shout :: c -> String
  shout c = '!' : render c

instance Text [Char] where
  render s = s

instance (a ~ Char) => Text (Maybe a) where
  render = maybe "" pure

class Named a where
  name :: String
  both :: forall b. Named b => String
  both = name @a ++ "&" ++ name @b
  tagged :: forall b. Show b => b -> String
  tagged b = name @a ++ show ([b] :: [b])

instance Named Int where
  name = "Int"

instance Named Bool where
  name = "Bool"
  tagged :: forall c. Show c => c -> String
  tagged c = "Bool/" ++ show (Just c :: Maybe c)

instance Named a => Named [a] where
  name = "[" ++ name @a ++ "]"
  tagged x = name @a ++ "s" ++ show x

pair :: forall b a. (Show a, Read a, Show b, Read b) => String -> String
pair s = show (read @a s) ++ show (read @b s)

field :: forall s a. (KnownSymbol s, Show a) => Proxy s -> a -> String
field p a = symbolVal p ++ "=" ++ show a

label :: String
label = symbolVal (Proxy :: Proxy "label") ++ field (Proxy @"x") (3 :: Int)

unused :: forall a. Named a => [a] -> String
unused _ = both @a @Int
