module M (run) where
import qualified Data.ByteString as B
go :: Int -> B.ByteString -> B.ByteString -> Int -> Int
go 0 _ _ acc = acc
go n t u acc = go (n - 1) t u (if B.null (t <> u) then acc else acc + 1)
run :: Int -> Int
run n = go n (B.pack (replicate 500 65)) (B.pack [65]) 0
