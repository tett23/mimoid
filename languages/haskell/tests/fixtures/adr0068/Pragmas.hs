{-# LANGUAGE CPP #-}
module Main where

#include "limits.h"

#define PHASE INLINE [1]

f, g :: Int -> Int
f x = x + FIRST
{-# PHASE f #-}
g x = x * 2
{-# NOINLINE g
  #-}

{-# RULES
"f" f = g
#if FIRST > 3
"g" g = f #-}
shown :: Int
shown = f 1
#else
  #-}
shown :: Int
shown = g FIRST
#endif

main :: IO ()
main = print (shown, f 1)
