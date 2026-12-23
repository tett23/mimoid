module M (run) where
import qualified Data.Text as T
go :: Int -> T.Text -> T.Text -> Int -> Int
go 0 _ _ acc = acc
go n t u acc = go (n - 1) t u (if T.null (T.append t u) then acc else acc + 1)
run :: Int -> Int
run n = go n (T.replicate 500 (T.pack "a")) (T.pack "x") 0
