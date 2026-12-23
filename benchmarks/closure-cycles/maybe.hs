-- A `maybe` that is on no loop, called three million times.
module Main where
step :: Int -> Int -> Maybe Int
step a x = if x < 0 then Nothing else Just (a + x)
f :: Int -> Int -> Int
f a x = maybe 0 (\b -> b + 1) (step a x)
rep :: Int -> Int -> Int
rep n acc = if n == 0 then acc else acc `seq` rep (n - 1) (f acc n)
g :: Int -> Int -> Int
g acc n = acc `seq` maybe acc (\m -> g (acc + 1) m) (if n == 0 then Nothing else Just (n - 1))
runs :: Int -> Int -> Int
runs k acc = if k == 0 then acc else acc `seq` runs (k - 1) (acc + g 0 300)
main :: IO ()
main = print (rep 3000000 0)
