-- Finite maps (ADR 0049). These functions are builtins of the lowering for now.
module Data.Map.Strict (Map, empty, insert, findWithDefault) where

data Map k v

empty :: Map k v
insert :: Ord k => k -> v -> Map k v -> Map k v
findWithDefault :: Ord k => v -> k -> Map k v -> v
