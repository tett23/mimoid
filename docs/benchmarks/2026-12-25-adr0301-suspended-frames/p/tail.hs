ev, od :: Int -> Bool
ev 0 = True
ev n = od (n - 1)
od 0 = False
od n = ev (n - 1)
loop :: Int -> Int -> Int
loop 0 a = a
loop n a = a `seq` loop (n - 1) (a + n)
app :: (Int -> Int -> Int) -> Int -> Int -> Int
app f n a = if n == 0 then a else f (n - 1) $! (a + 1)
go :: Int -> Int -> Int
go n a = app go n a
main :: IO ()
main = do
  print (ev 1000000)
  print (loop 1000000 0)
  print (go 1000000 0)
