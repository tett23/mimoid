-- Functions on Maybe (ADR 0049).
module Data.Maybe (fromMaybe, listToMaybe) where

fromMaybe :: a -> Maybe a -> a
fromMaybe d Nothing = d
fromMaybe _ (Just x) = x

listToMaybe :: [a] -> Maybe a
listToMaybe [] = Nothing
listToMaybe (x:_) = Just x
