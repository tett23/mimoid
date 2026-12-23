#!/bin/sh
# Writes the loop of each function, and compiles it with the compilers before and after.
#   usage: gen.sh <mimoid-hs before> <mimoid-hs after>, in an empty directory
B0=$1; B1=$2
g(){ cat > $1.hs <<X
module Main where
main :: IO ()
main = print (go (300000 :: Int) 0.0)
go :: Int -> Double -> Double
go 0 acc = acc
go n acc = let x = $3 in go (n - 1) (acc + $2)
X
$B0 $1.hs -o $1.0; $B1 $1.hs -o $1.1; }
X='fromIntegral n * 1.0e-4'; U='fromIntegral n * 3.3e-6'
g base 'x' "$X"
g exp 'exp x' "$X - 15"
g sin 'sin x' "$X"; g cos 'cos x' "$X"; g tan 'tan x' "$X"; g log 'log x' "$X"; g atan 'atan x' "$X"
g asin 'asin x' "$U"; g acos 'acos x' "$U"; g sinh 'sinh x' "$X - 15"; g cosh 'cosh x' "$X - 15"; g tanh 'tanh x' "$X - 15"
g asinh 'asinh x' "$X"; g acosh 'acosh (x + 1)' "$X"; g atanh 'atanh x' "$U"; g pow 'x ** 1.7' "$X"; g show 'fromIntegral (length (show x))' "$X"; g read '(read "0.123" + x)' "$X"
