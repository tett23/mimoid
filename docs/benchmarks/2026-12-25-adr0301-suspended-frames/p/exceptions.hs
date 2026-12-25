import Control.Exception

deep :: Int -> Int
deep 0 = error "bottom"
deep n = 1 + deep (n - 1)

nest :: Int -> Int -> IO Int
nest size 0 = evaluate (foldr (+) 0 [1 .. size] + error "inner")
nest size n = do
  r <- try (nest size (n - 1)) :: IO (Either ErrorCall Int)
  case r of
    Left (ErrorCall m) -> if n `mod` 1000 == 0 then throwIO (ErrorCall (m ++ "!")) else throwIO (ErrorCall m)
    Right v -> return v

run :: Int -> IO ()
run n = do
  a <- try (evaluate (foldr (+) (error "end") [1 .. n :: Int])) :: IO (Either ErrorCall Int)
  print (either (\(ErrorCall m) -> m) show a)
  b <- try (evaluate (deep n)) :: IO (Either ErrorCall Int)
  print (either (\(ErrorCall m) -> m) show b)
  c <- try (nest (n `div` 2) (n `div` 5)) :: IO (Either ErrorCall Int)
  print (either (\(ErrorCall m) -> m) show c)
  let x = foldr (+) (error "again") [1 .. n :: Int]
  d <- try (evaluate x) :: IO (Either ErrorCall Int)
  e <- try (evaluate x) :: IO (Either ErrorCall Int)
  print (either (\(ErrorCall m) -> m) show d, either (\(ErrorCall m) -> m) show e)
  print (foldr (+) 0 [1 .. n :: Int])

main :: IO ()
main = run 100000
