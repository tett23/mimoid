import Data.IORef
data Node = Node Int (IORef [Node])
ring :: Int -> IO Node
ring n = do
  a <- newIORef []
  b <- newIORef [Node n a]
  writeIORef a [Node (n + 1) b]
  return (Node n a)
next :: Node -> IO Int
next (Node _ r) = do
  ns <- readIORef r
  case ns of
    Node k _ : _ -> return k
    [] -> return 0
-- The rings are in use until the calls below return.
held :: Int -> IO Int
held 0 = return 0
held n = do
  x <- ring n
  s <- held (n - 1)
  k <- next x
  return ((k + s) `mod` 1000003)
-- The rings are garbage while the calls below run.
dropped :: Int -> IO Int
dropped 0 = return 0
dropped n = do
  k <- ring n >>= next
  s <- dropped (n - 1)
  return ((k + s) `mod` 1000003)
main :: IO ()
main = do
  held 20000 >>= print
  dropped 100000 >>= print
