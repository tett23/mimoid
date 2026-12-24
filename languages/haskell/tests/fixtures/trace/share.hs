module Main where
import Debug.Trace

f ~(a, b) = a + b

main :: IO ()
main = print (f (trace "once" (1, 2)))
