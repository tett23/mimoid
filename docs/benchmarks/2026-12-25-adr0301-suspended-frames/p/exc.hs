import Control.Exception
deep :: Int -> Int
deep 0 = error "bottom"
deep n = 1 + deep (n - 1)
nest :: Int -> IO Int
nest 0 = evaluate (foldr (+) 0 [1 .. 50000] + error "inner")
nest n = do
  r <- try (nest (n - 1)) :: IO (Either ErrorCall Int)
  case r of
    Left (ErrorCall m) -> if n `mod` 1000 == 0 then throwIO (ErrorCall (m ++ "!")) else throwIO (ErrorCall m)
    Right v -> return v
main :: IO ()
main = do
  a <- try (evaluate (foldr (+) (error "end") [1 .. 100000 :: Int])) :: IO (Either ErrorCall Int)
  print (either (\(ErrorCall m) -> m) show a)
  b <- try (evaluate (deep 100000)) :: IO (Either ErrorCall Int)
  print (either (\(ErrorCall m) -> m) show b)
  c <- try (nest 20000) :: IO (Either ErrorCall Int)
  print (either (\(ErrorCall m) -> m) show c)
  let x = foldr (+) (error "again") [1 .. 100000 :: Int]
  d <- try (evaluate x) :: IO (Either ErrorCall Int)
  e <- try (evaluate x) :: IO (Either ErrorCall Int)
  print (either (\(ErrorCall m) -> m) show d, either (\(ErrorCall m) -> m) show e)
  print (foldr (+) 0 [1 .. 100000 :: Int])
